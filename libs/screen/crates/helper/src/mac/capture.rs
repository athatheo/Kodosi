use std::{
    ptr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use bytes::Bytes;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    AllocAnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFRetained, CFString, CGPoint, CGRect, CGSize, Type,
};
use objc2_core_graphics::{kCGColorSpaceSRGB, kCGDisplayStreamYCbCrMatrix_ITU_R_709_2};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeFlags};
use objc2_core_video::{
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString, NSValue};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCFrameStatus, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamFrameInfoDirtyRects, SCStreamFrameInfoScreenRect,
    SCStreamFrameInfoStatus, SCStreamOutput, SCStreamOutputType,
};
use screen::link::Source;
use stream::Region;
use stream_encode::{Encoder, Picture, Settings};
use tokio::sync::mpsc;

use super::{completed, describe, item, rect, session::Event, sources::Content, value};

const QUEUE_DEPTH: isize = 6;
const FRAME_RATE: i32 = 60;
const WHOLE: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wanted {
    pub(super) source: Source,
    pub(super) region: Option<Region>,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) struct Capture {
    pub(super) source: Source,
    stream: Retained<SCStream>,
    configuration: Retained<SCStreamConfiguration>,
    pub(super) frames: Arc<Frames>,
    _taker: Retained<Taker>,
    _queue: DispatchRetained<DispatchQueue>,
}

impl Capture {
    pub(super) async fn start(
        content: &Content,
        wanted: Wanted,
        frames: Arc<Frames>,
    ) -> Result<Self, String> {
        let (filter, display) = filter(content, wanted.source)?;
        // SAFETY: `SCStreamConfiguration::new` has no preconditions.
        let configuration = unsafe { SCStreamConfiguration::new() };
        configure(&configuration);
        resize(&configuration, wanted, display);
        frames.shows(display);
        let taker = Taker::new(Arc::clone(&frames));
        let queue = DispatchQueue::new("com.kodosi.screen.frames", None);
        // SAFETY: the filter and configuration are valid, and `taker` is dropped after the stream.
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &configuration,
                Some(ProtocolObject::from_ref(&*taker)),
            )
        };
        // SAFETY: the output lives as long as the stream, and the queue is serial.
        unsafe {
            stream.addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*taker),
                SCStreamOutputType::Screen,
                Some(&queue),
            )
        }
        .map_err(|error| describe(&error))?;
        // SAFETY: `done` takes the handler's nullable error.
        completed(|done| unsafe { stream.startCaptureWithCompletionHandler(Some(done)) }).await?;
        Ok(Self {
            source: wanted.source,
            stream,
            configuration,
            frames,
            _taker: taker,
            _queue: queue,
        })
    }

    pub(super) async fn update(&self, content: &Content, wanted: Wanted) -> Result<(), String> {
        let display = match wanted.source {
            Source::Display { id } => {
                Some(display_frame(content, id).ok_or("the display is gone")?)
            }
            Source::Window { .. } => None,
        };
        // The encoder can request a new keyframe from its retained image on a
        // codec change. Only geometry changes require a ScreenCaptureKit update.
        if !resize(&self.configuration, wanted, display) {
            return Ok(());
        }
        // SAFETY: the configuration is valid, and `done` takes the handler's nullable error.
        completed(|done| unsafe {
            self.stream
                .updateConfiguration_completionHandler(&self.configuration, Some(done));
        })
        .await?;
        self.frames.shows(display);
        Ok(())
    }

    pub(super) fn refresh_origin(&self, content: &Content) {
        if let Source::Display { id } = self.source
            && let Some(frame) = display_frame(content, id)
        {
            self.frames.relocate(frame.origin);
        }
    }

    pub(super) async fn stop(self) {
        // SAFETY: `done` takes the handler's nullable error.
        let stopped =
            completed(|done| unsafe { self.stream.stopCaptureWithCompletionHandler(Some(done)) })
                .await;
        drop(stopped);
    }
}

fn display_frame(content: &Content, id: u32) -> Option<CGRect> {
    // SAFETY: the display is retained from the current content snapshot.
    content
        .display(id)
        .map(|display| unsafe { display.frame() })
}

fn filter(
    content: &Content,
    source: Source,
) -> Result<(Retained<SCContentFilter>, Option<CGRect>), String> {
    match source {
        Source::Display { id } => {
            let display = content.display(id).ok_or("the display is gone")?;
            // SAFETY: `display` comes from the content snapshot, and no window is excluded.
            let filter = unsafe {
                SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::new(),
                )
            };
            // SAFETY: `frame` only reads a display of the valid content snapshot.
            Ok((filter, Some(unsafe { display.frame() })))
        }
        Source::Window { id } => {
            let window = content.window(id).ok_or("the window is gone")?;
            // SAFETY: `window` is a valid window from the content snapshot.
            let filter = unsafe {
                SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
            };
            Ok((filter, None))
        }
    }
}

fn resize(configuration: &SCStreamConfiguration, wanted: Wanted, display: Option<CGRect>) -> bool {
    let area = display.map(|display| {
        wanted.region.map_or_else(
            || CGRect::new(CGPoint::ZERO, display.size),
            |region| {
                CGRect::new(
                    CGPoint::new(region.x, region.y),
                    CGSize::new(region.width, region.height),
                )
            },
        )
    });
    // SAFETY: this configuration belongs to the session, which updates it serially.
    unsafe {
        if configuration.width() == wanted.width as usize
            && configuration.height() == wanted.height as usize
            && area.is_none_or(|area| configuration.sourceRect() == area)
        {
            return false;
        }
        configuration.setWidth(wanted.width as usize);
        configuration.setHeight(wanted.height as usize);
        if let Some(area) = area {
            configuration.setSourceRect(area);
        }
    }
    true
}

fn configure(configuration: &SCStreamConfiguration) {
    let frame_interval = CMTime {
        value: 1,
        timescale: FRAME_RATE,
        flags: CMTimeFlags::Valid,
        epoch: 0,
    };
    // SAFETY: each value is in its setter's documented range, and the color constants are static.
    unsafe {
        configuration.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        configuration.setColorMatrix(kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
        configuration.setColorSpaceName(kCGColorSpaceSRGB);
        configuration.setMinimumFrameInterval(frame_interval);
        configuration.setQueueDepth(QUEUE_DEPTH);
        configuration.setShowsCursor(false);
        configuration.setScalesToFit(true);
        configuration.setIgnoreShadowsSingleWindow(true);
        configuration.setCaptureResolution(SCCaptureResolutionType::Best);
    }
}

pub(super) struct Frames {
    pub(super) generation: u64,
    encoding: Mutex<Encoding>,
    events: mpsc::UnboundedSender<Event>,
}

struct Encoding {
    encoder: Encoder,
    settings: Settings,
    display: Option<CGRect>,
    fresh: bool,
}

impl Frames {
    pub(super) fn new(
        generation: u64,
        settings: Settings,
        say: mpsc::Sender<Bytes>,
        events: mpsc::UnboundedSender<Event>,
    ) -> Arc<Self> {
        let sent = Arc::new(crate::common::Pictures {
            generation,
            failed: Event::Failed,
            say,
            events: events.clone(),
        });
        Arc::new(Self {
            generation,
            encoding: Mutex::new(Encoding {
                encoder: Encoder::new(settings, sent),
                settings,
                display: None,
                fresh: true,
            }),
            events,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Encoding> {
        self.encoding.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn encode_as(&self, next: Settings) {
        let Encoding {
            encoder, settings, ..
        } = &mut *self.lock();
        crate::common::apply_settings(encoder, settings, next);
    }

    pub(super) fn encoder(&self, work: impl FnOnce(&mut Encoder)) {
        work(&mut self.lock().encoder);
    }

    fn shows(&self, display: Option<CGRect>) {
        let mut encoding = self.lock();
        encoding.display = display;
        encoding.fresh = true;
    }

    fn relocate(&self, origin: CGPoint) {
        // The crop is display-relative. ScreenRect in each sample is global.
        // Keep the configured extent until updateConfiguration has completed.
        if let Some(display) = &mut self.lock().display {
            display.origin = origin;
        }
    }

    fn took(&self, sample: &CMSampleBuffer) {
        let Some(info) = info(sample) else {
            return;
        };
        if status(&info) != Some(SCFrameStatus::Complete) {
            return;
        }
        // SAFETY: the sample is valid during the call.
        let Some(picture) = (unsafe { sample.image_buffer() }) else {
            return;
        };
        let pixels =
            number(CVPixelBufferGetWidth(&picture)) * number(CVPixelBufferGetHeight(&picture));
        let changed = dirty(&info).map_or(1.0, |dirty| (dirty / pixels.max(1.0)).min(1.0));
        let mut encoding = self.lock();
        let region = encoding.display.and_then(|display| region(display, &info));
        let changed = if std::mem::take(&mut encoding.fresh) {
            1.0
        } else {
            changed
        };
        encoding
            .encoder
            .encode(Picture::Nv12(&picture), region, changed);
    }

    fn failed(&self, problem: String) {
        drop(self.events.send(Event::Failed(self.generation, problem)));
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "KodosiScreenFrames"]
    #[ivars = Arc<Frames>]
    struct Taker;

    unsafe impl NSObjectProtocol for Taker {}

    unsafe impl SCStreamOutput for Taker {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn took(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind == SCStreamOutputType::Screen {
                self.ivars().took(sample);
            }
        }
    }

    unsafe impl SCStreamDelegate for Taker {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _stream: &SCStream, error: &NSError) {
            self.ivars().failed(describe(error));
        }
    }
);

impl Taker {
    fn new(frames: Arc<Frames>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(frames);
        // SAFETY: `this` is freshly allocated, and `NSObject`'s `init` takes no arguments.
        unsafe { msg_send![super(this), init] }
    }
}

#[derive(Clone, Copy)]
enum Key {
    Status,
    ScreenRect,
    DirtyRects,
}

fn frame_info(key: Key) -> &'static CFString {
    // SAFETY: the constants are static, and an `NSString` is toll-free bridged to `CFString`.
    unsafe {
        let key: &NSString = match key {
            Key::Status => SCStreamFrameInfoStatus,
            Key::ScreenRect => SCStreamFrameInfoScreenRect,
            Key::DirtyRects => SCStreamFrameInfoDirtyRects,
        };
        &*ptr::from_ref(key).cast::<CFString>()
    }
}

fn info(sample: &CMSampleBuffer) -> Option<CFRetained<CFDictionary>> {
    // SAFETY: the sample is valid during the call.
    let attachments = unsafe { sample.sample_attachments_array(false) }?;
    item::<CFDictionary>(&attachments, 0).map(Type::retain)
}

fn status(info: &CFDictionary) -> Option<SCFrameStatus> {
    value::<CFNumber>(info, frame_info(Key::Status))?
        .as_i64()
        .and_then(|status| isize::try_from(status).ok())
        .map(SCFrameStatus)
}

fn attachment(info: &CFDictionary, key: Key) -> Option<&AnyObject> {
    // SAFETY: these ScreenCaptureKit attachments are Foundation objects borrowed from
    // the immutable sample dictionary. Check the concrete class before using a value.
    unsafe {
        info.value(ptr::from_ref(frame_info(key)).cast())
            .cast::<AnyObject>()
            .as_ref()
    }
}

fn rectangle(object: &AnyObject) -> Option<CGRect> {
    // The SDK documents boxed CGRects. ScreenCaptureKit also uses Core Graphics
    // dictionaries for rectangle metadata.
    let bounds = if let Some(dictionary) = object.downcast_ref::<NSDictionary>() {
        let dictionary: &CFDictionary<AnyObject, AnyObject> = dictionary.as_ref();
        rect(dictionary.as_opaque())?
    } else {
        object.downcast_ref::<NSValue>()?.get_rect()?
    };
    let CGSize { width, height } = bounds.size;
    (bounds.origin.x.is_finite()
        && bounds.origin.y.is_finite()
        && width.is_finite()
        && height.is_finite()
        && width >= 0.0
        && height >= 0.0)
        .then_some(bounds)
}

fn dirty(info: &CFDictionary) -> Option<f64> {
    let rects = attachment(info, Key::DirtyRects)?.downcast_ref::<NSArray>()?;
    // A partial sum would make the encoder underestimate an unfamiliar update.
    rects.iter().try_fold(0.0, |area, object| {
        let size = rectangle(&object)?.size;
        Some(area + size.width * size.height)
    })
}

fn region(display: CGRect, info: &CFDictionary) -> Option<Region> {
    let shown = rectangle(attachment(info, Key::ScreenRect)?)?;
    if shown.size.width == 0.0 || shown.size.height == 0.0 {
        return None;
    }
    let region = Region {
        x: shown.origin.x - display.origin.x,
        y: shown.origin.y - display.origin.y,
        width: shown.size.width,
        height: shown.size.height,
    };
    let whole = region.x.abs() < WHOLE
        && region.y.abs() < WHOLE
        && (region.width - display.size.width).abs() < WHOLE
        && (region.height - display.size.height).abs() < WHOLE;
    (!whole).then_some(region)
}

fn number(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use objc2::runtime::AnyObject;
    use objc2_core_foundation::{CFArray, CFDictionary, CFType, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::CGRectCreateDictionaryRepresentation;
    use objc2_foundation::{NSArray, NSDictionary, NSString, NSValue};
    use objc2_screen_capture_kit::SCStreamConfiguration;
    use screen::link::Source;

    use super::{Key, Region, Wanted, configure, dirty, frame_info, region, resize};

    fn changed(objects: &[&AnyObject]) -> Option<f64> {
        let array = NSArray::from_slice(objects);
        let rects: &CFArray<AnyObject> = array.as_ref();
        let info = CFDictionary::from_slices(&[frame_info(Key::DirtyRects)], &[rects]);
        dirty(info.as_opaque())
    }

    #[test]
    fn dirty_rectangles_accept_boxed_values_and_dictionaries() {
        let first = NSValue::new(CGRect::new(CGPoint::ZERO, CGSize::new(4.0, 5.0)));
        let second = CGRectCreateDictionaryRepresentation(CGRect::new(
            CGPoint::new(16.0, 10.0),
            CGSize::new(8.0, 6.0),
        ));
        let second: &CFType = second.as_ref();
        let second: &AnyObject = second.as_ref();
        assert_eq!(changed(&[]), Some(0.0));
        assert_eq!(changed(&[second]), Some(48.0));
        assert_eq!(changed(&[&first]), Some(20.0));
        assert_eq!(changed(&[&first, second]), Some(68.0));
    }

    #[test]
    fn only_a_new_crop_or_pixel_size_reconfigures_capture() {
        // SAFETY: creating a configuration needs no stream or screen access.
        let configuration = unsafe { SCStreamConfiguration::new() };
        let left = CGRect::new(CGPoint::new(-1600., -100.), CGSize::new(1600., 900.));
        let right = CGRect::new(CGPoint::new(1920., 240.), left.size);
        let mut wanted = Wanted {
            source: Source::Display { id: 1 },
            region: None,
            width: 800,
            height: 450,
        };
        configure(&configuration);
        assert!(resize(&configuration, wanted, Some(left)));
        assert!(!resize(&configuration, wanted, Some(right)));
        wanted.region = Some(Region {
            x: 200.,
            y: 100.,
            width: 800.,
            height: 450.,
        });
        assert!(resize(&configuration, wanted, Some(right)));
        assert!(!resize(&configuration, wanted, Some(left)));
        wanted.width = 1200;
        assert!(resize(&configuration, wanted, Some(left)));
        wanted.region = None;
        assert!(resize(&configuration, wanted, Some(left)));
        let window = Wanted {
            source: Source::Window { id: 2 },
            ..wanted
        };
        // SAFETY: creating a configuration needs no stream or screen access.
        let configuration = unsafe { SCStreamConfiguration::new() };
        assert!(resize(&configuration, window, None));
        assert!(!resize(&configuration, window, None));
    }

    #[test]
    fn screen_rectangles_are_relative_to_the_shared_display() {
        let display = CGRect::new(CGPoint::new(-1600.0, -100.0), CGSize::new(1600.0, 900.0));
        let crop = CGRect::new(CGPoint::new(-1400.0, 0.0), CGSize::new(800.0, 450.0));
        let offset = |shown| {
            let shown = NSValue::new(shown);
            let key: &NSString = frame_info(Key::ScreenRect).as_ref();
            let info = NSDictionary::from_slices(&[key], &[&*shown]);
            let info: &CFDictionary<NSString, NSValue> = info.as_ref();
            region(display, info.as_opaque())
        };
        assert_eq!(offset(display), None);
        assert_eq!(offset(CGRect::ZERO), None);
        assert_eq!(
            offset(crop),
            Some(Region {
                x: 200.0,
                y: 100.0,
                width: 800.0,
                height: 450.0
            })
        );
        let dictionary = CGRectCreateDictionaryRepresentation(crop);
        let info = CFDictionary::from_slices(&[frame_info(Key::ScreenRect)], &[&*dictionary]);
        assert_eq!(region(display, info.as_opaque()), offset(crop));
    }

    #[test]
    fn unrecognized_damage_is_not_an_unchanged_frame() {
        let first = NSValue::new(CGRect::new(CGPoint::ZERO, CGSize::new(4.0, 5.0)));
        let unknown = NSValue::new(CGPoint::ZERO);
        let invalid = NSValue::new(CGRect::new(CGPoint::ZERO, CGSize::new(f64::NAN, 1.0)));
        assert_eq!(changed(&[&first, &unknown]), None);
        assert_eq!(changed(&[&invalid]), None);
    }
}
