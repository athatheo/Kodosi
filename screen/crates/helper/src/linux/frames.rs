//! The encoder of the shown source's pictures, which the capture's thread feeds and the link to
//! the host steers, and how a picture takes the part and the size that the host wants, whichever
//! way the helper shares the screen.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};
use screen::link;
use stream::{Encoded, Region};
use stream_encode::{Crop, Dmabuf, Encoder, Imported, Output, Picture, Settings};
use tokio::sync::mpsc;

use super::Told;

/// A region this close to the whole display shows all of it.
const WHOLE: f64 = 0.5;
/// The largest pointer picture that the helper takes, in pixels.
pub(super) const LARGEST_POINTER: u16 = 256;

/// The encoder, which the capture's thread feeds and the link steers.
pub(super) struct Frames {
    encoding: Mutex<Encoding>,
}

struct Encoding {
    encoder: Encoder,
    settings: Settings,
}

impl Frames {
    pub(super) fn new<E: Told>(
        settings: Settings,
        say: mpsc::Sender<Bytes>,
        events: mpsc::UnboundedSender<E>,
    ) -> Arc<Self> {
        Arc::new(Self {
            encoding: Mutex::new(Encoding {
                encoder: Encoder::new(settings, Arc::new(Sent { say, events })),
                settings,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Encoding> {
        self.encoding.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn encode_as(&self, settings: Settings) {
        let mut encoding = self.lock();
        if settings.format != encoding.settings.format {
            encoding.encoder.set_format(settings.format);
        }
        if settings.bitrate != encoding.settings.bitrate {
            encoding.encoder.set_bitrate(settings.bitrate);
        }
        if settings.pace != encoding.settings.pace {
            encoding.encoder.set_pace(settings.pace);
        }
        encoding.settings = settings;
    }

    pub(super) fn encoder(&self, work: impl FnOnce(&mut Encoder)) {
        work(&mut self.lock().encoder);
    }

    pub(super) fn encode(&self, picture: Picture<'_>, region: Option<Region>, changed: f64) {
        self.lock().encoder.encode(picture, region, changed);
    }

    pub(super) fn imports(&self) -> bool {
        self.lock().encoder.imports()
    }

    pub(super) fn import(&self, buffer: &Dmabuf<'_>) -> Option<Imported> {
        self.lock().encoder.import(buffer)
    }

    pub(super) fn encode_imported(
        &self,
        frame: &Imported,
        crop: Crop,
        size: (usize, usize),
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        self.lock()
            .encoder
            .encode_imported(frame, crop, size, region, changed)
    }
}

/// Sends encoded frames to the host. A full link drops a frame, which the encoder repairs.
struct Sent<E> {
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<E>,
}

impl<E: Told> Output for Sent<E> {
    fn frame(&self, frame: Encoded) -> bool {
        self.say.try_send(link::frame(&frame)).is_ok()
    }

    fn failed(&self, problem: String) {
        drop(self.events.send(E::failed(problem)));
    }

    fn redraw(&self) {
        drop(self.events.send(E::redraw()));
    }
}

/// The pixels that `region` shows of a display whose size is `points` in points and `pixels` in
/// pixels, and the region, or `None` when it shows all of the display.
pub(super) fn crop(
    region: Option<Region>,
    points: (f64, f64),
    pixels: (f64, f64),
) -> (Crop, Option<Region>) {
    let (width, height) = pixels;
    let whole = Crop {
        left: 0.0,
        top: 0.0,
        width,
        height,
    };
    let Some(region) = region else {
        return (whole, None);
    };
    let (across, down) = (width / points.0.max(1.0), height / points.1.max(1.0));
    let left = (region.x * across).clamp(0.0, width - 1.0);
    let top = (region.y * down).clamp(0.0, height - 1.0);
    let crop = Crop {
        left,
        top,
        width: (region.width * across).clamp(1.0, width - left),
        height: (region.height * down).clamp(1.0, height - top),
    };
    let shows_all = crop.left < WHOLE
        && crop.top < WHOLE
        && (crop.width - width).abs() < WHOLE
        && (crop.height - height).abs() < WHOLE;
    if shows_all {
        (whole, None)
    } else {
        (crop, Some(region))
    }
}

/// Scales `crop` of `rows` rows of `row` pixels of four bytes each into `scaled` at `size`, in
/// rows without padding. Returns false when it cannot.
pub(super) fn scale(
    pixels: &[u8],
    (row, rows): (u32, u32),
    crop: Crop,
    size: (u32, u32),
    resizer: &mut Resizer,
    scaled: &mut Vec<u8>,
) -> bool {
    let Ok(source) = ImageRef::new(row, rows, pixels, PixelType::U8x4) else {
        return false;
    };
    scaled.resize(
        usize::try_from(size.0).unwrap_or_default()
            * usize::try_from(size.1).unwrap_or_default()
            * 4,
        0,
    );
    let Ok(mut target) = Image::from_slice_u8(size.0, size.1, scaled, PixelType::U8x4) else {
        return false;
    };
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
        .crop(crop.left, crop.top, crop.width, crop.height)
        .use_alpha(false);
    resizer.resize(&source, &mut target, &options).is_ok()
}
