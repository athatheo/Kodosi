use std::{
    ptr::{self, NonNull},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use block2::RcBlock;
use objc2::{AllocAnyThread, rc::Retained};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSCursor, NSImage};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGDataProvider, CGEvent, CGImage};
use objc2_foundation::{NSDictionary, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use screen::link::{Pointer, Shape, Source};

use super::{app, sources};
use crate::common::{self, Cursor, Places};

const EVERY: f64 = 1.0 / 60.0;
const IDLE_CHECK: Duration = Duration::from_millis(48);
const SHARPEST: f64 = 6.0;

pub(super) struct Pointing {
    cursor: Cursor,
    source: Option<Source>,
    timer: Option<Retained<NSTimer>>,
    resting: Option<(CGPoint, Instant)>,
    last: Option<(Retained<NSImage>, CGPoint, u64)>,
}

impl Pointing {
    pub(super) fn new(places: Places) -> Self {
        Self {
            cursor: Cursor::new(places, 0),
            source: None,
            timer: None,
            resting: None,
            last: None,
        }
    }

    pub(super) fn follow(&mut self, capture: Option<(Source, u64)>) {
        self.source = capture.map(|(source, _)| source);
        self.cursor
            .follow(capture.map_or(0, |(_, generation)| generation));
        self.resting = None;
        match (self.source, &self.timer) {
            (Some(_), None) => {
                let look = RcBlock::new(|_: NonNull<NSTimer>| app::pointing(Self::look));
                // SAFETY: the block accepts the firing timer. The timer and its run
                // loop live on the main thread, including while a menu is tracking.
                self.timer = Some(unsafe {
                    let timer = NSTimer::timerWithTimeInterval_repeats_block(EVERY, true, &look);
                    NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
                    timer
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
        let Some(event) = CGEvent::new(None) else {
            return;
        };
        let at = CGEvent::location(Some(&event));
        let now = Instant::now();
        // The pointer can change its picture where it rests, so it is looked at now and then.
        if self
            .resting
            .is_some_and(|(last, until)| last == at && now < until)
        {
            return;
        }
        let bounds = self
            .source
            .and_then(sources::bounds)
            .filter(|&bounds| sources::contains(bounds, at));
        let pointer = if let Some(bounds) = bounds {
            let Some(shape) = self.shape() else { return };
            Some(Pointer {
                x: at.x - bounds.origin.x,
                y: at.y - bounds.origin.y,
                shape,
            })
        } else {
            None
        };
        let moved = self.cursor.show(pointer);
        self.resting = (!moved).then_some((at, now + IDLE_CHECK));
    }

    fn shape(&mut self) -> Option<u64> {
        #[expect(
            deprecated,
            reason = "viewers need this API to draw the system pointer with the correct shape"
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
        self.cursor.learn(id, || picture(&image, hotspot, id))?;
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
    Some(common::shape_id((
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
