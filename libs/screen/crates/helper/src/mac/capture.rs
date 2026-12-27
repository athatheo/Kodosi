use std::{ptr, sync::Arc};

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
    CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString, NSValue};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCFrameStatus, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamFrameInfoDirtyRects, SCStreamFrameInfoScreenRect,
    SCStreamFrameInfoStatus, SCStreamOutput, SCStreamOutputType,
};
use screen::link::{Capture as Wanted, Source, WindowId};
use stream::Region;
use stream_encode::Picture;

use super::{
    completed, describe,
    input::Hands,
    item,
    power::Assertion,
    rect,
    sources::{self, Content},
    value,
};
use crate::common::Frames;

const QUEUE_DEPTH: isize = 6;
const FRAME_RATE: i32 = 60;
const WHOLE: f64 = 0.5;

pub(super) struct Capture {
    pub(super) hands: Hands,
    pub(super) frames: Arc<Frames>,
    stream: Retained<SCStream>,
    configuration: Retained<SCStreamConfiguration>,
    _taker: Retained<Taker>,
    _queue: DispatchRetained<DispatchQueue>,
    _awake: Option<Assertion>,
}

impl Capture {
    pub(super) async fn start(
        content: &Content,
        wanted: Wanted,
        window: Option<WindowId>,
        frames: Arc<Frames>,
    ) -> Result<Self, String> {
        let filter = filter(content, wanted.source)?;
        // SAFETY: `SCStreamConfiguration::new` has no preconditions.
        let configuration = unsafe { SCStreamConfiguration::new() };
        configure(&configuration);
        resize(&configuration, wanted);
        let taker = Taker::new(Arc::clone(&frames));
        let queue = DispatchQueue::new("com.kodosi.screen.frames", None);
        // SAFETY: the filter and configuration are valid. `taker` outlives the stream.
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
            hands: Hands::new(window),
            frames,
            stream,
            configuration,
            _taker: taker,
            _queue: queue,
            _awake: Assertion::display_stays_on(),
        })
    }

    pub(super) async fn update(&self, wanted: Wanted) -> Result<(), String> {
        if !resize(&self.configuration, wanted) {
            return Ok(());
        }
        // SAFETY: the configuration is valid, and `done` takes the handler's nullable error.
        completed(|done| unsafe {
            self.stream
                .updateConfiguration_completionHandler(&self.configuration, Some(done));
        })
        .await?;
        self.frames.lock().fresh = true;
        Ok(())
    }

    pub(super) async fn stop(mut self) {
        self.hands.let_go();
        // SAFETY: `done` takes the handler's nullable error.
        let stopped =
            completed(|done| unsafe { self.stream.stopCaptureWithCompletionHandler(Some(done)) })
                .await;
        drop(stopped);
    }
}

fn filter(content: &Content, source: Source) -> Result<Retained<SCContentFilter>, String> {
    match source {
        Source::Display { id } => {
            let display = content.display(id).ok_or("the display is gone")?;
            // SAFETY: `display` comes from the content snapshot, and no window is excluded.
            Ok(unsafe {
                SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::new(),
                )
            })
        }
        Source::Window { id } => {
            let window = content.window(id).ok_or("the window is gone")?;
            // SAFETY: `window` is a valid window from the content snapshot.
            Ok(unsafe {
                SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
            })
        }
    }
}

/// Says whether the stream needs the changed configuration.
fn resize(configuration: &SCStreamConfiguration, wanted: Wanted) -> bool {
    let format = if wanted.settings.format.detail {
        kCVPixelFormatType_32BGRA
    } else {
        kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
    };
    let area = match (wanted.source, wanted.region) {
        (Source::Window { .. }, _) => None,
        (Source::Display { .. }, Some(region)) => Some(CGRect::new(
            CGPoint::new(region.x, region.y),
            CGSize::new(region.width, region.height),
        )),
        (Source::Display { .. }, None) => {
            let (width, height) = wanted.size;
            Some(CGRect::new(CGPoint::ZERO, CGSize::new(width, height)))
        }
    };
    // SAFETY: this configuration belongs to the session, which updates it serially.
    unsafe {
        if configuration.width() == wanted.width as usize
            && configuration.height() == wanted.height as usize
            && configuration.pixelFormat() == format
            && area.is_none_or(|area| configuration.sourceRect() == area)
        {
            return false;
        }
        configuration.setWidth(wanted.width as usize);
        configuration.setHeight(wanted.height as usize);
        configuration.setPixelFormat(format);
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

impl Frames {
    fn took(&self, sample: &CMSampleBuffer) {
        if !self.showing() {
            return;
        }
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
        let display = match self.source {
            Source::Display { .. } => sources::bounds(self.source),
            Source::Window { .. } => None,
        };
        let region = display.and_then(|display| region(display, &info));
        let mut encoding = self.lock();
        let changed = if std::mem::take(&mut encoding.fresh) {
            1.0
        } else {
            changed
        };
        let format = CVPixelBufferGetPixelFormatType(&picture);
        if format == kCVPixelFormatType_32BGRA {
            encoding
                .encoder
                .encode(Picture::Captured(&picture), region, changed);
        } else if format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange {
            encoding
                .encoder
                .encode(Picture::Nv12(&picture), region, changed);
        }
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
