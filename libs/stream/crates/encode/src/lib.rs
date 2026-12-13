use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub use stream::{Codec, Encoded, Format, FrameKind, Pace, Region};
#[cfg(target_os = "macos")]
pub use videotoolbox::prepare_bgra;

#[cfg(not(target_os = "macos"))]
mod h264;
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
const FRAME_RATE: u32 = Pace::Acting.frame_rate();
const RETRY: Duration = Duration::from_millis(100);

fn retry_after(refusals: u32) -> Duration {
    RETRY * 2_u32.pow(refusals.clamp(1, 4) - 1)
}

fn due(pace: Pace, last: Option<Instant>, now: Instant) -> Result<(), Instant> {
    let Some(last) = last else {
        return Ok(());
    };
    let slack = Pace::Acting.frame_time() / 2;
    let frame = last + pace.frame_time();
    if now + slack >= frame {
        return Ok(());
    }
    // During interaction an isolated update should go out at the next
    // frame boundary. At 30 Hz, allow the newer of two 60 Hz captures
    // to replace the pending picture even if the second arrives late.
    Err(match pace {
        Pace::Acting => frame,
        Pace::Watching => frame + slack,
    })
}

pub trait Output: Send + Sync + 'static {
    fn frame(&self, frame: Encoded) -> bool;
    fn failed(&self, problem: String);
    fn redraw(&self) {}
}

#[derive(Clone, Copy)]
pub enum Picture<'a> {
    Pixels {
        bgra: &'a [u8],
        width: usize,
        height: usize,
    },
    #[cfg(target_os = "macos")]
    /// A borrowed surface, only valid until encode returns.
    Surface(&'a objc2_io_surface::IOSurfaceRef),
    /// A recycled BGRA surface. Its owner must check IOSurfaceIsInUse before writing it again.
    #[cfg(target_os = "macos")]
    Pooled(&'a objc2_io_surface::IOSurfaceRef),
    #[cfg(target_os = "macos")]
    Nv12(&'a objc2_core_video::CVPixelBuffer),
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
pub struct Dmabuf<'a> {
    pub fd: std::os::fd::BorrowedFd<'a>,
    pub width: u32,
    pub height: u32,
    pub offset: u32,
    pub pitch: u32,
    pub modifier: u64,
    pub red_first: bool,
}

#[cfg(target_os = "linux")]
pub struct Imported(vaapi::Surface);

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
    #[cfg(not(target_os = "macos"))]
    Pixels {
        encoder: pixels::Encoder,
        #[cfg(target_os = "linux")]
        importer: Option<vaapi::Importer>,
    },
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
const LARGEST_ON_GRAPHICS: (u32, u32) = (4096, 2304);
#[cfg(not(target_os = "macos"))]
const LARGEST_ON_PROCESSOR: (u32, u32) = (1920, 1080);

impl Encoder {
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

    pub fn encodable() -> Vec<Codec> {
        #[cfg(target_os = "macos")]
        return videotoolbox::encodable();
        #[cfg(target_os = "linux")]
        return vaapi::encodable().unwrap_or(&[Codec::H264]).to_vec();
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        return vec![Codec::H264];
    }

    pub fn new(settings: Settings, output: Arc<dyn Output>) -> Self {
        #[cfg(target_os = "macos")]
        return Self(Backend::VideoToolbox(videotoolbox::Encoder::new(
            settings, output,
        )));
        #[cfg(not(target_os = "macos"))]
        Self::pixels(
            settings,
            output,
            #[cfg(target_os = "linux")]
            false,
        )
    }

    /// PipeWire needs to know whether it can negotiate DMA-BUF before
    /// capture starts. Pixel-only producers can leave setup to the worker.
    #[cfg(target_os = "linux")]
    pub fn with_imports(settings: Settings, output: Arc<dyn Output>) -> Self {
        Self::pixels(settings, output, true)
    }

    #[cfg(not(target_os = "macos"))]
    fn pixels(
        settings: Settings,
        output: Arc<dyn Output>,
        #[cfg(target_os = "linux")] imports: bool,
    ) -> Self {
        #[cfg(target_os = "linux")]
        let prepared = if imports { vaapi::open() } else { None };
        #[cfg(target_os = "linux")]
        let importer = prepared.as_deref().map(vaapi::Importer::new);
        Self(Backend::Pixels {
            encoder: pixels::Encoder::start(move |shared| {
                #[cfg(target_os = "linux")]
                let gpu = if imports { prepared } else { vaapi::open() };
                #[cfg(target_os = "linux")]
                if let Some(gpu) = gpu
                    && vaapi::work(gpu, settings, output.as_ref(), shared)
                {
                    return;
                }
                h264::work(settings.bitrate, settings.pace, output.as_ref(), shared);
            }),
            #[cfg(target_os = "linux")]
            importer,
        })
    }

    #[cfg(target_os = "macos")]
    pub fn stills(format: Format, output: Arc<dyn Output>) -> Self {
        Self(Backend::VideoToolbox(videotoolbox::Encoder::stills(
            format, output,
        )))
    }

    pub fn encode(&mut self, picture: Picture<'_>, region: Option<Region>, changed: f64) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.encode(picture, region, changed),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.encode(picture, region, changed),
        }
    }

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

    pub fn recover(&mut self, marks: &[u64]) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.recover(marks),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => {
                let _ = marks;
                encoder.want_key();
            }
        }
    }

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

    pub fn set_format(&mut self, format: Format) {
        match &mut self.0 {
            #[cfg(target_os = "macos")]
            Backend::VideoToolbox(encoder) => encoder.set_format(format),
            #[cfg(not(target_os = "macos"))]
            Backend::Pixels { encoder, .. } => encoder.set_format(format),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_isolated_update_during_interaction_wakes_at_the_next_frame_boundary() {
        let last = Instant::now();
        let frame = Pace::Acting.frame_time();
        let early = last + Duration::from_millis(3);
        assert_eq!(due(Pace::Acting, Some(last), early), Err(last + frame));
        assert!(due(Pace::Acting, Some(last), last + frame).is_ok());
        assert!(due(Pace::Acting, Some(last), last + Duration::from_secs(3)).is_ok());
    }

    #[test]
    fn a_watcher_can_replace_the_first_of_two_captures_until_the_second_arrives() {
        let last = Instant::now();
        let first = last + Pace::Acting.frame_time();
        let second = last + Pace::Watching.frame_time() + Duration::from_millis(3);
        assert!(matches!(due(Pace::Watching, Some(last), first), Err(wake) if wake > second));
        assert!(due(Pace::Watching, Some(last), second).is_ok());
        assert!(due(Pace::Acting, Some(last), first).is_ok());
    }
}
