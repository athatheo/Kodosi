use std::{
    ptr,
    time::{Duration, Instant},
};

use objc2::{
    encode::{Encoding, RefEncode},
    msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyClass, AnyObject, ProtocolObject},
};
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize,
};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight,
    kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLOrigin, MTLPixelFormat, MTLSize,
    MTLTextureDescriptor,
};
use shared_browser::link::FromEngine;
use stream::{Format, Size};
use stream_encode::{Encoder, Picture};

use crate::{
    client::{Damage, damage},
    engine::{self, Painting},
    link::Link,
};

// One shown, one being copied, and independent readers for video and a still.
// Grow only when every existing surface is busy.
const MOST_SURFACES: usize = 4;
const REDRAW_MS: i64 = 16;
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const BYTES_PER_PIXEL: usize = 4;
// Small updates cost less CPU than submitting a blit on unified memory.
// Leave larger transfers to the GPU.
const PATCH_PIXELS: usize = 1024 * 1024 / BYTES_PER_PIXEL;
const SETTLE: Duration = Duration::from_millis(500);
const STILL_EVERY: Duration = Duration::from_secs(3);

#[repr(C)]
struct CGColor {
    _opaque: [u8; 0],
}

// SAFETY: matches Objective-C's type encoding for `CGColorRef`.
unsafe impl RefEncode for CGColor {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSMainConnectionID() -> u32;
    fn CGColorCreateSRGB(red: f64, green: f64, blue: f64, alpha: f64) -> *mut CGColor;
    fn CGColorRelease(color: *mut CGColor);
}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    static kCAGravityTopLeft: &'static AnyObject;
    static kCAGravityResizeAspect: &'static AnyObject;
}

pub(crate) struct Layer {
    window: i64,
    link: Link,
    context: Retained<AnyObject>,
    root: Retained<AnyObject>,
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    shown: Option<Surface>,
    spare: Vec<Surface>,
    painting: Option<Painting>,
    pub(crate) tab: Option<i64>,
    reported: bool,
    needs_redraw: bool,
    encoder: Option<Encoder>,
    stills: Stills,
    looking: bool,
}

#[derive(Default)]
struct Stills {
    waiting: Option<Instant>,
    drawn: Option<Instant>,
    made: Option<Instant>,
}

impl Stills {
    fn drawn(&mut self, now: Instant) {
        self.waiting.get_or_insert(now);
        self.drawn = Some(now);
    }

    fn wanted(&mut self, now: Instant) {
        self.waiting.get_or_insert(now);
    }

    fn due_in(&self, now: Instant) -> Option<Duration> {
        let waiting = self.waiting?;
        let rested = self.drawn.unwrap_or(waiting) + SETTLE;
        let due = rested.min(waiting + STILL_EVERY);
        let due = self.made.map_or(due, |made| due.max(made + STILL_EVERY));
        Some(due.saturating_duration_since(now))
    }

    fn made(&mut self, now: Instant) {
        self.waiting = None;
        self.made = Some(now);
    }
}

struct Surface {
    raw: CFRetained<IOSurfaceRef>,
    width: usize,
    height: usize,
    missing: Damage,
}

impl Surface {
    fn new(width: usize, height: usize, format: u32) -> Option<Self> {
        // SAFETY: these are the framework's immutable property keys.
        let keys = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
            ]
        };
        let values = [
            i64::try_from(width).ok()?,
            i64::try_from(height).ok()?,
            i64::try_from(BYTES_PER_PIXEL).ok()?,
            i64::from(format),
        ]
        .map(CFNumber::new_i64);
        let properties =
            CFDictionary::from_slices(&keys, &values.each_ref().map(std::ops::Deref::deref));
        // SAFETY: the properties describe a single plane of four-byte pixels.
        let raw = unsafe { IOSurfaceRef::new(properties.as_opaque()) }?;
        Some(Self {
            raw,
            width,
            height,
            missing: Damage::full(width, height),
        })
    }

    fn like(source: &IOSurfaceRef) -> Option<Self> {
        let target = Self::new(source.width(), source.height(), source.pixel_format())?;
        if let Some(values) = source.all_values() {
            // SAFETY: the dictionary contains IOSurface metadata from the matching source.
            unsafe { target.raw.set_values(&values) };
        }
        Some(target)
    }

    fn picture(&self) -> Picture<'_> {
        Picture::Pooled(&self.raw)
    }

    fn write(&mut self, pixels: &[u8]) -> bool {
        let stride = self.width * BYTES_PER_PIXEL;
        if pixels.len() != stride * self.height {
            return false;
        }
        // SAFETY: CEF supplied a complete, tightly packed image separate from our surface.
        unsafe { self.copy_rows(pixels.as_ptr(), stride) }
    }

    // An unavailable CPU mapping falls back to Metal. Once locked, finish
    // both accesses before returning the borrowed image to CEF.
    fn read_patch(&mut self, source: &IOSurfaceRef) -> Result<bool, String> {
        let stride = source.bytes_per_row();
        if source.plane_count() != 0
            || stride < self.width * BYTES_PER_PIXEL
            || stride
                .checked_mul(self.height)
                .is_none_or(|bytes| bytes > source.alloc_size())
        {
            return Ok(false);
        }
        let options = IOSurfaceLockOptions::ReadOnly;
        // SAFETY: CEF's source and our private surface are distinct. The
        // source is a single BGRA plane of the same dimensions and stays
        // locked during the copy. Never read padding between pixel rows.
        unsafe {
            if source.lock(options, ptr::null_mut()) != 0 {
                return Ok(false);
            }
            let copied = self.copy_rows(source.base_address().cast::<u8>().as_ptr(), stride);
            if source.unlock(options, ptr::null_mut()) != 0 || !copied {
                return Err("could not update the browser picture".to_owned());
            }
            Ok(true)
        }
    }

    // SAFETY: source must have self.height readable BGRA rows of self.width
    // pixels at the supplied stride and must not overlap this surface.
    unsafe fn copy_rows(&mut self, source: *const u8, source_stride: usize) -> bool {
        let row = self.width * BYTES_PER_PIXEL;
        let stride = self.raw.bytes_per_row();
        if row == 0 || stride < row {
            return false;
        }
        let Damage {
            left,
            top,
            right,
            bottom,
        } = self.missing;
        let options = IOSurfaceLockOptions::empty();
        // SAFETY: damage is the union of valid regions for this exact size.
        // The destination is unused and locked for writing throughout.
        unsafe {
            if self.raw.lock(options, ptr::null_mut()) != 0 {
                return false;
            }
            let base = self.raw.base_address().cast::<u8>().as_ptr();
            if stride == row && source_stride == row && left == 0 && right == self.width {
                ptr::copy_nonoverlapping(
                    source.add(top * row),
                    base.add(top * row),
                    (bottom - top) * row,
                );
            } else {
                let start = left * BYTES_PER_PIXEL;
                let bytes = (right - left) * BYTES_PER_PIXEL;
                for y in top..bottom {
                    ptr::copy_nonoverlapping(
                        source.add(y * source_stride + start),
                        base.add(y * stride + start),
                        bytes,
                    );
                }
            }
            self.raw.unlock(options, ptr::null_mut()) == 0
        }
    }
}

impl Layer {
    pub(crate) fn new(window: i64, link: Link) -> Result<Self, String> {
        let options = CFDictionary::<CFString, CFType>::from_slices(&[], &[]);
        // SAFETY: matching selectors and types; `MTLCreateSystemDefaultDevice` returns a +1 object.
        let (context, root, device, queue) = unsafe {
            let context_class =
                AnyClass::get(c"CAContext").ok_or("Core Animation has no CAContext")?;
            let layer_class = AnyClass::get(c"CALayer").ok_or("Core Animation has no CALayer")?;
            let context: Option<Retained<AnyObject>> = msg_send![
                context_class,
                contextWithCGSConnection: CGSMainConnectionID(),
                options: CFRetained::as_ptr(&options).as_ptr().cast::<AnyObject>()
            ];
            let context = context.ok_or("Core Animation made no context")?;
            let root: Option<Retained<AnyObject>> = msg_send![layer_class, new];
            let root = root.ok_or("Core Animation made no layer")?;
            let device = MTLCreateSystemDefaultDevice().ok_or("no Metal device")?;
            let queue = device.newCommandQueue();
            (context, root, device, queue.ok_or("no Metal queue")?)
        };
        transaction(|| {
            // SAFETY: `root` and `context` are valid, and `white` lives until `CGColorRelease`.
            unsafe {
                let white = CGColorCreateSRGB(1.0, 1.0, 1.0, 1.0);
                let _: () = msg_send![&*root, setBackgroundColor: white];
                CGColorRelease(white);
                let _: () = msg_send![&*root, setAnchorPoint: CGPoint::ZERO];
                let _: () = msg_send![&*root, setPosition: CGPoint::ZERO];
                let _: () = msg_send![&*root, setMasksToBounds: true];
                let _: () = msg_send![&*root, setOpaque: true];
                let _: () = msg_send![&*context, setLayer: &*root];
            }
        });
        Ok(Self {
            window,
            link,
            context,
            root,
            device,
            queue,
            shown: None,
            spare: Vec::new(),
            painting: None,
            tab: None,
            reported: false,
            needs_redraw: false,
            encoder: None,
            stills: Stills::default(),
            looking: false,
        })
    }

    pub(crate) fn draw_surface(
        &mut self,
        source: &IOSurfaceRef,
        size: Size,
        rects: Option<&[cef::Rect]>,
    ) -> Option<Picture<'_>> {
        if source.bytes_per_element() != BYTES_PER_PIXEL {
            self.fail("CEF's picture has another format");
            return None;
        }
        let mut target = self.free(
            source.width(),
            source.height(),
            Painting::Surface,
            rects,
            || Surface::like(source),
        )?;
        if let Err(problem) = self.copy(source, &mut target) {
            self.fail(&problem);
            return None;
        }
        self.show(target, size);
        self.shown.as_ref().map(Surface::picture)
    }

    pub(crate) fn draw_pixels(
        &mut self,
        pixels: &[u8],
        width: usize,
        height: usize,
        size: Size,
        rects: Option<&[cef::Rect]>,
    ) -> Option<Picture<'_>> {
        let mut target = self.free(width, height, Painting::Memory, rects, || {
            Surface::new(width, height, BGRA)
        })?;
        if !target.write(pixels) {
            self.fail("could not write the browser picture");
            return None;
        }
        self.show(target, size);
        self.shown.as_ref().map(Surface::picture)
    }

    pub(crate) fn resize(&self, size: Size) {
        if let Some(shown) = &self.shown {
            self.place(shown, size);
        }
    }

    pub(crate) fn select(&mut self, tab: Option<i64>) {
        self.invalidate();
        self.tab = tab;
        self.needs_redraw = false;
        self.stills = Stills::default();
        self.encoder = None;
        if tab.is_none() {
            self.spare.clear();
        }
    }

    pub(crate) fn want_still(&mut self) {
        self.stills.wanted(Instant::now());
        self.look();
    }

    pub(crate) fn looked(&mut self) {
        self.looking = false;
        self.look();
    }

    fn look(&mut self) {
        if self.looking || self.stills.drawn.is_none() {
            return;
        }
        let now = Instant::now();
        let Some(wait) = self.stills.due_in(now) else {
            return;
        };
        if !wait.is_zero() {
            self.looking = true;
            engine::look_at_stills(
                self.window,
                i64::try_from(wait.as_millis()).unwrap_or(i64::MAX),
            );
            return;
        }
        if let (Some(tab), Some(shown)) = (self.tab, &self.shown) {
            let encoder = if let Some(encoder) = self.encoder.as_mut() {
                encoder
            } else {
                let Some(output) = self.link.pictures(self.window, tab, true) else {
                    return;
                };
                self.encoder
                    .insert(Encoder::stills(Format::default(), output))
            };
            encoder.encode(shown.picture(), None, 1.0);
            self.stills.made(now);
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.painting = None;
    }

    fn free(
        &mut self,
        width: usize,
        height: usize,
        painting: Painting,
        rects: Option<&[cef::Rect]>,
        make: impl FnOnce() -> Option<Surface>,
    ) -> Option<Surface> {
        self.spare
            .retain(|surface| (surface.width, surface.height) == (width, height));
        // A held picture can miss multiple paints. Accumulate the damage
        // even on a frame for which we cannot get a free surface.
        let damage = damage(rects, width, height);
        let reset = self.painting.replace(painting) != Some(painting);
        for surface in self.spare.iter_mut().chain(&mut self.shown) {
            if reset || (surface.width, surface.height) != (width, height) {
                surface.missing = Damage::full(surface.width, surface.height);
            } else {
                surface.missing.include(damage);
            }
        }
        if let Some(index) = self
            .spare
            .iter()
            .position(|surface| !surface.raw.is_in_use())
        {
            return Some(self.spare.swap_remove(index));
        }
        if self.spare.len() + usize::from(self.shown.is_some()) < MOST_SURFACES {
            let surface = make();
            if surface.is_none() {
                self.fail("could not allocate the browser picture");
            }
            return surface;
        }
        if !self.needs_redraw {
            self.needs_redraw = engine::redraw(self.window, REDRAW_MS);
        }
        None
    }

    pub(crate) fn take_redraw(&mut self) -> Option<i64> {
        if std::mem::take(&mut self.needs_redraw) {
            self.tab
        } else {
            None
        }
    }

    fn copy(&self, source: &IOSurfaceRef, target: &mut Surface) -> Result<(), String> {
        let Damage {
            left,
            top,
            right,
            bottom,
        } = target.missing;
        let width = right - left;
        let height = bottom - top;
        if width * height <= PATCH_PIXELS
            && self.device.hasUnifiedMemory()
            && target.read_patch(source)?
        {
            return Ok(());
        }
        autoreleasepool(|_| {
            // SAFETY: both surfaces describe the same four-byte pixel layout.
            let descriptor = unsafe {
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::BGRA8Unorm,
                    target.width,
                    target.height,
                    false,
                )
            };
            let texture = |surface| {
                self.device
                    .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
            };
            let (from, to) = texture(source)
                .zip(texture(&target.raw))
                .ok_or("no texture of the picture")?;
            let buffer = self.queue.commandBuffer().ok_or("no command buffer")?;
            let blit = buffer.blitCommandEncoder().ok_or("no blit encoder")?;
            let origin = MTLOrigin {
                x: left,
                y: top,
                z: 0,
            };
            let extent = MTLSize {
                width,
                height,
                depth: 1,
            };
            // SAFETY: the textures have equal sizes and formats, and damage
            // lies within both. Finish the read before CEF reclaims the source.
            unsafe {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    &from, 0, 0, origin, extent, &to, 0, 0, origin,
                );
            }
            blit.endEncoding();
            buffer.commit();
            buffer.waitUntilCompleted();
            let status = buffer.status();
            (status == MTLCommandBufferStatus::Completed)
                .then_some(())
                .ok_or_else(|| format!("the copy of the picture failed: {}", status.0))
        })
    }

    fn show(&mut self, mut surface: Surface, size: Size) {
        surface.missing = Damage::default();
        self.needs_redraw = false;
        self.place(&surface, size);
        let size_in_pixels = (surface.width, surface.height);
        if let Some(earlier) = self.shown.replace(surface)
            && (earlier.width, earlier.height) == size_in_pixels
        {
            self.spare.push(earlier);
        }
        self.stills.drawn(Instant::now());
        self.look();
        if !self.reported {
            self.reported = true;
            // SAFETY: the context is live.
            let context: u32 = unsafe { msg_send![&*self.context, contextId] };
            self.link.send(&FromEngine::Layer {
                window: self.window,
                context,
                revision: 0,
            });
        }
    }

    fn place(&self, surface: &Surface, size: Size) {
        let scale = f64::from(size.scale);
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let drawn_at_size = crate::engine::drawn_at(size, surface.width, surface.height);
        transaction(|| {
            // SAFETY: `self.root` and `surface` are valid; the gravities are QuartzCore constants.
            unsafe {
                let root = &*self.root;
                let bounds = CGRect::new(CGPoint::ZERO, CGSize::new(width, height));
                let gravity = if drawn_at_size {
                    kCAGravityTopLeft
                } else {
                    kCAGravityResizeAspect
                };
                let _: () = msg_send![root, setBounds: bounds];
                let _: () = msg_send![root, setContentsScale: scale];
                let _: () = msg_send![root, setContentsGravity: gravity];
                let _: () = msg_send![root, setContents: CFRetained::as_ptr(&surface.raw).as_ptr().cast::<AnyObject>()];
            }
        });
    }

    fn fail(&mut self, problem: &str) {
        self.select(None);
        self.link.send(&FromEngine::NoLayer {
            window: self.window,
            problem: problem.to_owned(),
        });
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        // SAFETY: `self.context` is a valid `CAContext`; invalidating detaches hosted views.
        unsafe {
            let _: () = msg_send![&*self.context, invalidate];
        }
    }
}

fn transaction(change: impl FnOnce()) {
    let Some(class) = AnyClass::get(c"CATransaction") else {
        return change();
    };
    // SAFETY: `CATransaction` accepts `begin`, `setDisableActions:`, and `commit` in this order.
    unsafe {
        let _: () = msg_send![class, begin];
        let _: () = msg_send![class, setDisableActions: true];
    }
    change();
    // SAFETY: `commit` closes the transaction that `begin` opened.
    unsafe {
        let _: () = msg_send![class, commit];
    }
}

#[cfg(test)]
mod tests {
    use super::{BGRA, BYTES_PER_PIXEL, Damage, IOSurfaceLockOptions, Surface};
    use std::ptr;

    fn pixels_of(surface: &Surface) -> Vec<u8> {
        let stride = surface.raw.bytes_per_row();
        let options = IOSurfaceLockOptions::ReadOnly;
        // SAFETY: read each row of the owned surface with its actual stride while locked.
        unsafe {
            assert_eq!(surface.raw.lock(options, ptr::null_mut()), 0);
            let base = surface.raw.base_address().cast::<u8>().as_ptr();
            let copied = (0..surface.height)
                .flat_map(|y| {
                    std::slice::from_raw_parts(
                        base.add(y * stride),
                        surface.width * BYTES_PER_PIXEL,
                    )
                })
                .copied()
                .collect();
            assert_eq!(surface.raw.unlock(options, ptr::null_mut()), 0);
            copied
        }
    }

    #[test]
    fn reused_picture_catches_up_on_missed_paints_with_padded_rows() {
        let mut source = Surface::new(17, 4, BGRA).unwrap();
        let mut target = Surface::new(17, 4, BGRA).unwrap();
        let mut pixels = vec![5; 17 * 4 * BYTES_PER_PIXEL];
        assert!(target.write(&pixels));
        target.missing = Damage::default();
        for (x, y) in [(12, 1), (3, 2), (16, 3)] {
            target.missing.include(Damage {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            });
            let start = (17 * y + x) * BYTES_PER_PIXEL;
            pixels[start..start + BYTES_PER_PIXEL].fill(49);
        }
        assert!(source.write(&pixels));
        assert_eq!(target.read_patch(&source.raw), Ok(true));
        assert_eq!(pixels_of(&target), pixels);
    }

    #[test]
    fn software_paint_preserves_rows_and_rejects_truncated_input() {
        for width in [17, 256] {
            let mut surface = Surface::new(width, 3, BGRA).unwrap();
            let row = width * BYTES_PER_PIXEL;
            let pixels: Vec<u8> = [35, 72, 197]
                .into_iter()
                .flat_map(|value| std::iter::repeat_n(value, row))
                .collect();
            assert!(surface.write(&pixels));
            assert!(!surface.write(&pixels[..pixels.len() - 1]));
            assert_eq!(pixels_of(&surface), pixels);
        }
    }
}
