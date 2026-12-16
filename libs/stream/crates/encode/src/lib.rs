use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub use stream::{Codec, Encoded, EncoderCommand, Format, FrameKind, Pace, Region, Settings};
#[cfg(target_os = "macos")]
pub use videotoolbox::prepare_bgra;

mod detail;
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
    /// A ScreenCaptureKit BGRA buffer that may be retained until the worker reads it.
    #[cfg(target_os = "macos")]
    Captured(&'a objc2_core_video::CVPixelBuffer),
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

pub struct Encoder {
    settings: Settings,
    #[cfg(target_os = "macos")]
    backend: videotoolbox::Encoder,
    #[cfg(not(target_os = "macos"))]
    backend: pixels::Encoder,
    #[cfg(target_os = "linux")]
    importer: Option<vaapi::Importer>,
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
        return Self {
            settings,
            backend: videotoolbox::Encoder::new(settings, output),
        };
        #[cfg(not(target_os = "macos"))]
        Self::pixels(
            settings,
            output,
            #[cfg(target_os = "linux")]
            false,
        )
    }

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
        Self {
            settings,
            backend: pixels::Encoder::start(settings, output.clone(), move |shared| {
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
        }
    }

    #[cfg(target_os = "macos")]
    pub fn stills(format: Format, output: Arc<dyn Output>) -> Self {
        let settings = Settings {
            format,
            bitrate: 0,
            pace: Pace::Acting,
        };
        Self {
            settings,
            backend: videotoolbox::Encoder::start(settings, output, true),
        }
    }

    pub fn encode(&mut self, picture: Picture<'_>, region: Option<Region>, changed: f64) {
        self.backend.encode(picture, region, changed);
    }

    #[cfg(target_os = "linux")]
    pub fn imports(&self) -> bool {
        self.importer.is_some() && !pixels::lock(self.backend.shared()).gpu_stopped
    }

    #[cfg(target_os = "linux")]
    pub fn import(&self, buffer: &Dmabuf<'_>) -> Option<Imported> {
        self.importer.as_ref()?.import(buffer).map(Imported)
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
        let Some(importer) = &mut self.importer else {
            return false;
        };
        importer.encode(&mut self.backend, &frame.0, crop, size, region, changed)
    }

    pub fn configure(&mut self, next: Settings) {
        if next.format != self.settings.format {
            self.backend.set_format(next.format);
        }
        if next.bitrate != self.settings.bitrate {
            self.backend.set_bitrate(next.bitrate);
        }
        if next.pace != self.settings.pace {
            self.backend.set_pace(next.pace);
        }
        self.settings = next;
    }

    pub fn command(&mut self, command: &EncoderCommand) {
        match *command {
            EncoderCommand::Keyframe => self.backend.want_key(),
            #[cfg(target_os = "macos")]
            EncoderCommand::Recover(ref marks) => self.backend.recover(marks),
            #[cfg(not(target_os = "macos"))]
            EncoderCommand::Recover(_) => self.backend.want_key(),
            #[cfg(target_os = "macos")]
            EncoderCommand::Held(ref marks) => self.backend.held(marks),
            #[cfg(not(target_os = "macos"))]
            EncoderCommand::Held(_) => {}
            EncoderCommand::Format(format) => self.configure(Settings {
                format,
                ..self.settings
            }),
            EncoderCommand::Bitrate(bitrate) => self.configure(Settings {
                bitrate,
                ..self.settings
            }),
            EncoderCommand::Pace(pace) => self.configure(Settings {
                pace,
                ..self.settings
            }),
        }
    }
}
