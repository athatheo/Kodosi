use std::ptr::{self, NonNull};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use block2::RcBlock;
use bytes::Bytes;
use objc2::{AllocAnyThread, rc::Retained};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSCursor, NSImage};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGDataProvider, CGEvent, CGImage};
use objc2_foundation::{NSDictionary, NSTimer};
use screen::link::{self, FromHelper, Pointer, Shape, Source};
use tokio::sync::mpsc;

use super::{app, sources};

const EVERY: f64 = 1.0 / 60.0;
const SHARPEST: f64 = 6.0;

#[derive(Clone, Copy, PartialEq)]
enum Known {
    Nothing,
    Where(Option<Pointer>),
}

pub(super) struct Pointing {
    say: mpsc::Sender<Bytes>,
    source: Option<Source>,
    timer: Option<Retained<NSTimer>>,
    told: Known,
    shapes: link::CursorCache<()>,
    last: Option<(Retained<NSImage>, CGPoint, u64)>,
}

impl Pointing {
    pub(super) fn new(say: mpsc::Sender<Bytes>) -> Self {
        Self {
            say,
            source: None,
            timer: None,
            told: Known::Nothing,
            shapes: link::CursorCache::default(),
            last: None,
        }
    }

    pub(super) fn follow(&mut self, source: Option<Source>) {
        self.source = source;
        self.told = Known::Nothing;
        match (source, &self.timer) {
            (Some(_), None) => {
                let look = RcBlock::new(|_: NonNull<NSTimer>| app::pointing(Self::look));
                // SAFETY: `look` matches the timer block type, which takes the firing timer.
                self.timer = Some(unsafe {
                    NSTimer::scheduledTimerWithTimeInterval_repeats_block(EVERY, true, &look)
                });
            }
            (None, Some(timer)) => {
                timer.invalidate();
                self.timer = None;
            }
            _ => {}
        }
    }

    fn look(&mut self) {
        let Some(bounds) = self.source.and_then(sources::bounds) else {
            return;
        };
        let Some(event) = CGEvent::new(None) else {
            return;
        };
        let at = CGEvent::location(Some(&event));
        let pointer = if sources::contains(bounds, at) {
            let Some(shape) = self.shape() else {
                return;
            };
            Some(Pointer {
                x: at.x - bounds.origin.x,
                y: at.y - bounds.origin.y,
                shape,
            })
        } else {
            None
        };
        if self.told != Known::Where(pointer)
            && self
                .say
                .try_send(link::json(&FromHelper::Pointer { pointer }))
                .is_ok()
        {
            self.told = Known::Where(pointer);
        }
    }

    fn shape(&mut self) -> Option<u64> {
        #[expect(
            deprecated,
            reason = "viewers draw the pointer themselves, and only this tells what it looks like"
        )]
        let cursor = NSCursor::currentSystemCursor()?;
        let image = cursor.image();
        let hotspot = cursor.hotSpot();
        if let Some((last, at, id)) = &self.last
            && *at == hotspot
            && Retained::as_ptr(last) == Retained::as_ptr(&image)
        {
            return Some(*id);
        }
        let id = identity(&image, hotspot)?;
        if self.shapes.get(id).is_none() {
            crate::common::send_shape(&self.say, &mut self.shapes, || {
                picture(&image, hotspot, id)
            })?;
        }
        self.last = Some((image, hotspot, id));
        Some(id)
    }
}

fn identity(image: &NSImage, hotspot: CGPoint) -> Option<u64> {
    // SAFETY: the rectangle, context and hints may all be null, which selects the image's size.
    let picture =
        unsafe { image.CGImageForProposedRect_context_hints(ptr::null_mut(), None, None) }?;
    let pixels = CGDataProvider::data(CGImage::data_provider(Some(&picture)).as_deref())?;
    let size = image.size();
    // SAFETY: nothing changes the data while it is read.
    let bytes = unsafe { pixels.as_bytes_unchecked() };
    Some(crate::common::shape_id((
        bytes,
        size.width.to_bits(),
        size.height.to_bits(),
        hotspot.x.to_bits(),
        hotspot.y.to_bits(),
    )))
}

fn picture(image: &NSImage, hotspot: CGPoint, id: u64) -> Option<Shape> {
    let size = image.size();
    let mut pictures = image.representations().to_vec();
    pictures.sort_by_key(|picture| picture.pixelsWide());
    let sharpest = pictures
        .iter()
        .rev()
        .find(|picture| {
            let wide = i32::try_from(picture.pixelsWide()).unwrap_or(i32::MAX);
            f64::from(wide) <= size.width * SHARPEST
        })
        .or_else(|| pictures.first())?;
    // SAFETY: the rectangle, context and hints may all be null, which selects the picture's size.
    let drawn =
        unsafe { sharpest.CGImageForProposedRect_context_hints(ptr::null_mut(), None, None) }?;
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &drawn);
    // SAFETY: PNG encoding accepts an empty properties dictionary.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(Shape {
        id,
        png: STANDARD.encode(png.to_vec()),
        x: hotspot.x,
        y: hotspot.y,
        width: size.width,
        height: size.height,
    })
}
