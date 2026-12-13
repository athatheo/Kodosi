use std::{
    ptr::{self, NonNull},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use block2::RcBlock;
use bytes::Bytes;
use objc2::{AllocAnyThread, rc::Retained};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSCursor, NSImage};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGDataProvider, CGEvent, CGImage};
use objc2_foundation::{NSDictionary, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use screen::link::{Pointer, Shape, Source};
use tokio::sync::mpsc;

use super::{app, sources};

const EVERY: f64 = 1.0 / 60.0;
const IDLE_CHECK: Duration = Duration::from_millis(48);
const SHARPEST: f64 = 6.0;

pub(super) struct Pointing {
    cursor: crate::common::Cursor,
    source: Option<Source>,
    timer: Option<Retained<NSTimer>>,
    resting: Option<(CGPoint, Instant)>,
    last: Option<(Retained<NSImage>, CGPoint, u64)>,
}

impl Pointing {
    pub(super) fn new(say: mpsc::Sender<Bytes>) -> Self {
        Self {
            cursor: crate::common::Cursor::new(say, 0),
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
        if self.resting_at(at, now) || self.cursor.full() {
            return;
        }
        let bounds = self
            .source
            .and_then(sources::bounds)
            .filter(|&bounds| sources::contains(bounds, at));
        let pointer = if let Some(bounds) = bounds {
            // A temporary failure to publish the shape does not mean that
            // the pointer left the capture. Keep it until the next tick.
            let Some(shape) = self.shape() else { return };
            Some(Pointer {
                x: at.x - bounds.origin.x,
                y: at.y - bounds.origin.y,
                shape,
            })
        } else {
            None
        };
        self.report(at, pointer, now);
    }

    fn resting_at(&self, at: CGPoint, now: Instant) -> bool {
        self.resting
            .is_some_and(|(last, until)| last == at && now < until)
    }

    fn report(&mut self, at: CGPoint, pointer: Option<Pointer>, now: Instant) {
        // A stationary pointer can still change shape, or its window can move.
        // Recheck on the very next tick after a change or a full channel.
        if self.cursor.is_at(pointer) {
            self.resting = Some((at, now + IDLE_CHECK));
            return;
        }
        self.resting = None;
        self.cursor.show(pointer);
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
        if !self.cursor.knows(id) {
            self.cursor.send_shape(|| picture(&image, hotspot, id))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use screen::link::{self, FromHelper};

    #[test]
    fn resting_skips_only_unchanged_positions_and_rechecks_a_stationary_pointer() {
        let (say, mut messages) = mpsc::channel(1);
        let mut pointing = Pointing::new(say);
        let at = CGPoint::new(-60., 5.);
        let cursor = Some(Pointer {
            x: 40.,
            y: 5.,
            shape: 1,
        });
        let now = Instant::now();
        pointing.report(at, cursor, now);
        assert!(!pointing.resting_at(at, now));
        pointing.report(at, cursor, now);
        assert!(pointing.resting_at(at, now));
        assert!(!pointing.resting_at(CGPoint::new(-59., 5.), now));
        assert!(!pointing.resting_at(at, now + IDLE_CHECK));

        // The window moved out from under the pointer while the link was full.
        pointing.report(at, None, now + IDLE_CHECK);
        assert!(!pointing.resting_at(at, now + IDLE_CHECK));
        assert_eq!(
            messages.try_recv().unwrap(),
            link::json(&FromHelper::Pointer {
                generation: 0,
                pointer: cursor
            })
        );
        pointing.report(at, None, now + IDLE_CHECK);
        assert_eq!(
            messages.try_recv().unwrap(),
            link::json(&FromHelper::Pointer {
                generation: 0,
                pointer: None
            })
        );
        pointing.report(at, None, now + IDLE_CHECK);
        assert!(pointing.resting_at(at, now + IDLE_CHECK));
        pointing.follow(None);
        assert!(!pointing.resting_at(at, now + IDLE_CHECK));
    }
}
