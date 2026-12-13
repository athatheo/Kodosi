mod convert;
mod session;

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    thread::JoinHandle,
    time::Instant,
};

use objc2_core_foundation::{CFRetained, Type};
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use objc2_io_surface::IOSurfaceRef;
use stream::{Codec, Encoded, Format, FrameKind, Pace, Region};

use self::{
    convert::Converter,
    session::{Coded, Session, Shape},
};
use crate::{
    Output, Picture, RETRY, Settings,
    rate::{self, Choice, Rate, SETTLED, SHARP},
    retry_after,
};

const MOST_WAITING: usize = 2;

struct Buffer {
    picture: CFRetained<CVPixelBuffer>,
    region: Option<Region>,
}

// SAFETY: Core Video retains buffers atomically, and nothing writes a picture the encoder has.
unsafe impl Send for Buffer {}

struct Lease(CFRetained<IOSurfaceRef>);

// SAFETY: the pool only reuses a surface after every reader gives up its use count.
unsafe impl Send for Lease {}

impl Lease {
    fn new(surface: &IOSurfaceRef) -> Self {
        let retained = surface.retain();
        retained.increment_use_count();
        Self(retained)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.decrement_use_count();
    }
}

enum Input {
    Ready(Buffer),
    Pooled(Lease, Option<Region>),
}

impl Buffer {
    fn size(&self) -> (usize, usize) {
        (
            CVPixelBufferGetWidth(&self.picture),
            CVPixelBufferGetHeight(&self.picture),
        )
    }
}

fn even_size(surface: &IOSurfaceRef) -> (usize, usize) {
    (surface.width() & !1, surface.height() & !1)
}

impl Input {
    fn size(&self) -> (usize, usize) {
        match self {
            Self::Ready(buffer) => buffer.size(),
            Self::Pooled(surface, _) => even_size(&surface.0),
        }
    }

    fn prepare(self, converter: &mut Option<Converter>) -> Result<Buffer, String> {
        match self {
            Self::Ready(buffer) => Ok(buffer),
            Self::Pooled(surface, region) => objc2::rc::autoreleasepool(|_| {
                let (width, height) = even_size(&surface.0);
                let picture = converter_for(converter)?.surface(&surface.0, width, height)?;
                Ok(Buffer { picture, region })
            }),
        }
    }
}

fn converter_for(slot: &mut Option<Converter>) -> Result<&mut Converter, String> {
    if let Some(converter) = slot {
        return Ok(converter);
    }
    Ok(slot.insert(Converter::new()?))
}

/// Probe the codecs and compile the BGRA converter before the first paint.
/// Optional. A failed preparation is retried when a converter is created.
pub fn prepare_bgra() {
    objc2::rc::autoreleasepool(|_| {
        drop(encodable());
        Converter::prepare();
    });
}

pub(crate) fn encodable() -> Vec<Codec> {
    static CODECS: OnceLock<Vec<Codec>> = OnceLock::new();
    CODECS
        .get_or_init(|| {
            let mut codecs = vec![Codec::H264];
            if Session::supports(Codec::Hevc) {
                codecs.push(Codec::Hevc);
            }
            codecs
        })
        .clone()
}

#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Repair {
    #[default]
    None,
    Recover,
    Key,
}

struct Asked {
    number: usize,
    repair: Repair,
    region: Option<Region>,
    choice: Option<Choice>,
}

struct Slot {
    picture: Option<Input>,
    changed: f64,
    drawn_at: Instant,
    asked: VecDeque<Asked>,
    repair: Repair,
    held: Vec<u64>,
    format: Format,
    rate: Rate,
    retry_at: Option<Instant>,
    refusals: u32,
    failed: bool,
    stop: bool,
}

struct Gate {
    slot: Mutex<Slot>,
    ready: Condvar,
    output: Arc<dyn Output>,
    stills: bool,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<R>(&self, change: impl FnOnce(&mut Slot) -> R) -> R {
        let result = change(&mut self.lock());
        self.ready.notify_one();
        result
    }

    fn fail(&self, problem: String) {
        let first = !std::mem::replace(&mut self.lock().failed, true);
        if first {
            self.output.failed(problem);
        }
    }

    fn failed_submission(&self, choice: Option<Choice>, problem: String) {
        if let Some(choice) = choice {
            self.change(|slot| slot.rate.coded(choice, 0, Instant::now()));
        }
        self.fail(problem);
    }

    fn encoded(
        &self,
        marker: usize,
        status: i32,
        dropped: bool,
        sample: Option<Coded>,
        codec: Codec,
    ) {
        let Some(asked) = self.answered(marker, sample.is_some()) else {
            return;
        };
        let sent = sample.map(|coded| {
            let size = coded.data.len();
            let kind = if coded.key {
                FrameKind::Key
            } else if asked.repair == Repair::Recover {
                FrameKind::Anchor
            } else {
                FrameKind::Delta
            };
            let taken = self.output.frame(Encoded {
                codec,
                kind,
                mark: coded.mark,
                region: asked.region,
                data: coded.data,
            });
            (taken, size)
        });
        let mut slot = self.lock();
        let now = Instant::now();
        if let Some(choice) = asked.choice {
            let carried = sent.filter(|(taken, _)| *taken).map_or(0, |(_, size)| size);
            slot.rate.coded(choice, carried, now);
        }
        match sent {
            Some((false, _)) => {
                slot.refusals += 1;
                slot.repair = Repair::Key;
                slot.retry_at = Some(now + retry_after(slot.refusals));
            }
            None if status != 0 => {
                slot.repair = slot.repair.max(asked.repair);
                drop(slot);
                self.fail(format!("the encoder failed: {status}"));
                self.ready.notify_one();
                return;
            }
            None => {
                // A dropped picture can be retried. An unreadable one may
                // have become a reference, so start again with a key.
                let repair = if dropped { asked.repair } else { Repair::Key };
                slot.repair = slot.repair.max(repair);
                slot.retry_at = Some(now + RETRY);
            }
            Some((true, _)) => slot.refusals = 0,
        }
        drop(slot);
        self.ready.notify_one();
    }

    fn answered(&self, number: usize, produced: bool) -> Option<Asked> {
        let mut guard = self.lock();
        let slot = &mut *guard;
        let at = slot.asked.iter().position(|asked| asked.number == number)?;
        // Reordering is disabled. A delivered picture supersedes any
        // unanswered predecessors. A synchronous drop does not.
        if !produced {
            return slot.asked.remove(at);
        }
        for skipped in slot.asked.drain(..at) {
            if let Some(choice) = skipped.choice {
                slot.rate.coded(choice, 0, Instant::now());
            }
        }
        slot.asked.pop_front()
    }
}

pub(crate) struct Encoder {
    gate: Arc<Gate>,
    converter: Option<Converter>,
    worker: Option<JoinHandle<()>>,
}

impl Encoder {
    pub(crate) fn new(settings: Settings, output: Arc<dyn Output>) -> Self {
        Self::start(settings, output, false)
    }

    pub(crate) fn stills(format: Format, output: Arc<dyn Output>) -> Self {
        let settings = Settings {
            format,
            bitrate: 0,
            pace: Pace::Acting,
        };
        Self::start(settings, output, true)
    }

    fn start(settings: Settings, output: Arc<dyn Output>, stills: bool) -> Self {
        let now = Instant::now();
        let gate = Arc::new(Gate {
            slot: Mutex::new(Slot {
                picture: None,
                changed: 0.0,
                drawn_at: now,
                asked: VecDeque::new(),
                repair: Repair::Key,
                held: Vec::new(),
                format: settings.format,
                rate: Rate::new(settings.bitrate, settings.pace, now),
                retry_at: None,
                refusals: 0,
                failed: false,
                stop: false,
            }),
            ready: Condvar::new(),
            output,
            stills,
        });
        let working = Arc::clone(&gate);
        let worker = std::thread::Builder::new()
            .name("kodosi-encoder".to_owned())
            .spawn(move || work(&working))
            .ok();
        Self {
            gate,
            converter: None,
            worker,
        }
    }

    pub(crate) fn encode(&mut self, picture: Picture<'_>, region: Option<Region>, changed: f64) {
        match self.input(picture, region) {
            Ok(Some(input)) => {
                // Release superseded pictures outside the encoder lock.
                drop(self.gate.change(|slot| {
                    slot.changed = (slot.changed + changed).min(1.0);
                    slot.drawn_at = Instant::now();
                    slot.retry_at = None;
                    slot.picture.replace(input)
                }));
            }
            Ok(None) => {}
            Err(problem) => self.gate.fail(problem),
        }
    }

    fn input(
        &mut self,
        picture: Picture<'_>,
        region: Option<Region>,
    ) -> Result<Option<Input>, String> {
        let picture = match picture {
            Picture::Nv12(buffer) => buffer.retain(),
            Picture::Surface(surface) | Picture::Pooled(surface) => {
                let (width, height) = even_size(surface);
                if width < 2 || height < 2 {
                    return Ok(None);
                }
                if matches!(picture, Picture::Pooled(_)) {
                    return Ok(Some(Input::Pooled(Lease::new(surface), region)));
                }
                converter_for(&mut self.converter)?.surface(surface, width, height)?
            }
            Picture::Pixels {
                bgra,
                width,
                height,
            } => {
                let (even_width, even_height) = (width & !1, height & !1);
                if even_width < 2 || even_height < 2 {
                    return Ok(None);
                }
                converter_for(&mut self.converter)?.pixels(
                    bgra,
                    even_width,
                    even_height,
                    width * 4,
                )?
            }
        };
        Ok(Some(Input::Ready(Buffer { picture, region })))
    }

    pub(crate) fn want_key(&self) {
        self.gate.change(|slot| slot.repair = Repair::Key);
    }

    pub(crate) fn recover(&self, marks: &[u64]) {
        // The worker can wake immediately. Give it the confirmed references
        // in the same submission or VideoToolbox may encode a full keyframe.
        self.gate.change(|slot| {
            slot.held.extend_from_slice(marks);
            slot.repair = slot.repair.max(Repair::Recover);
        });
    }

    pub(crate) fn held(&self, marks: &[u64]) {
        self.gate.change(|slot| slot.held.extend_from_slice(marks));
    }

    pub(crate) fn set_bitrate(&self, bitrate: u32) {
        self.gate
            .change(|slot| slot.rate.set_bitrate(bitrate, Instant::now()));
    }

    pub(crate) fn set_pace(&self, pace: Pace) {
        self.gate.change(|slot| slot.rate.set_pace(pace));
    }

    pub(crate) fn set_format(&self, format: Format) {
        self.gate.change(|slot| {
            slot.format = format;
            slot.repair = Repair::Key;
        });
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.gate.change(|slot| slot.stop = true);
        if let Some(worker) = self.worker.take() {
            drop(worker.join());
        }
    }
}

enum Making {
    New,
    Repair,
    Pass,
}

struct Submission {
    picture: Option<Input>,
    restart: bool,
    repair: Repair,
    held: Vec<u64>,
    format: Format,
    choice: Option<Choice>,
}

fn next(gate: &Gate, last: Option<&Buffer>, shape: Option<Shape>) -> Option<Submission> {
    let mut slot = gate.lock();
    loop {
        if slot.stop {
            return None;
        }
        let now = Instant::now();
        let wake = if slot.asked.len() < MOST_WAITING {
            match plan(&mut slot, gate.stills, last, shape, now) {
                Ok(submission) => return Some(submission),
                Err(wake) => wake,
            }
        } else {
            None
        };
        slot = match wake {
            Some(at) => {
                gate.ready
                    .wait_timeout(slot, at.saturating_duration_since(now))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            None => gate
                .ready
                .wait(slot)
                .unwrap_or_else(PoisonError::into_inner),
        };
    }
}

fn plan(
    slot: &mut Slot,
    stills: bool,
    last: Option<&Buffer>,
    shape: Option<Shape>,
    now: Instant,
) -> Result<Submission, Option<Instant>> {
    let retry_due = slot.retry_at.is_some_and(|at| at <= now);
    let repair_due = retry_due || (slot.retry_at.is_none() && slot.repair != Repair::None);
    let ((width, height), making) = match (&slot.picture, last) {
        (Some(picture), _) => (picture.size(), Making::New),
        (None, Some(last)) if repair_due => (last.size(), Making::Repair),
        (None, Some(last)) if !stills && slot.retry_at.is_none() => (last.size(), Making::Pass),
        _ => return Err(slot.retry_at.filter(|at| *at > now)),
    };
    let restart = shape != Some((width, height, slot.format));
    let repair = if stills || restart || (slot.repair == Repair::Recover && !slot.format.anchors) {
        Repair::Key
    } else {
        slot.repair
    };
    let pixels = rate::pixels(width, height);
    let choice = match making {
        _ if stills => None,
        Making::New => Some(
            slot.rate
                .picture(slot.changed, repair != Repair::None, pixels, now)
                .map_err(Some)?,
        ),
        Making::Repair => Some(
            slot.rate
                .repair(repair != Repair::None, pixels, now)
                .map_err(Some)?,
        ),
        Making::Pass => {
            let settled = slot.drawn_at + SETTLED;
            if slot.rate.sharp() {
                return Err(None);
            }
            if now < settled {
                return Err(Some(settled));
            }
            Some(slot.rate.pass(pixels, now).ok_or(None)?.map_err(Some)?)
        }
    };
    if slot.picture.is_some() {
        slot.changed = 0.0;
    }
    if retry_due {
        slot.retry_at = None;
    }
    slot.repair = Repair::None;
    Ok(Submission {
        picture: slot.picture.take(),
        restart,
        repair,
        held: std::mem::take(&mut slot.held),
        format: slot.format,
        choice,
    })
}

fn work(gate: &Arc<Gate>) {
    let started = Instant::now();
    let mut session: Option<Session> = None;
    let mut last: Option<Buffer> = None;
    let mut converter = None;
    let mut submitted: usize = 0;
    while let Some(submission) = next(gate, last.as_ref(), session.as_ref().map(Session::shape)) {
        if let Some(input) = submission.picture {
            match input.prepare(&mut converter) {
                Ok(buffer) => last = Some(buffer),
                Err(problem) => {
                    gate.failed_submission(submission.choice, problem);
                    continue;
                }
            }
        }
        let Some(buffer) = &last else {
            continue;
        };
        let picture = &buffer.picture;
        if submission.restart {
            session = None;
            let (width, height) = buffer.size();
            match Session::start(width, height, submission.format, gate) {
                Ok(started) => session = Some(started),
                Err(problem) => {
                    gate.failed_submission(submission.choice, problem);
                    continue;
                }
            }
        }
        let Some(session) = &session else {
            continue;
        };
        let quantizer = submission
            .choice
            .as_ref()
            .map_or(SHARP, |choice| choice.quantizer);
        submitted = submitted.wrapping_add(1);
        gate.change(|slot| {
            slot.asked.push_back(Asked {
                number: submitted,
                repair: submission.repair,
                region: buffer.region,
                choice: submission.choice,
            });
        });
        let (status, dropped) = session.encode(
            picture,
            started.elapsed(),
            submission.repair,
            &submission.held,
            quantizer,
            submitted,
        );
        if status != 0 || dropped {
            // VideoToolbox can also call us before encode returns.
            // Completing by number makes a second notification harmless.
            gate.encoded(submitted, status, dropped, None, submission.format.codec);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    };

    use objc2_core_foundation::CFRetained;
    use objc2_core_video::{CVPixelBufferCreate, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange};
    use stream::{Codec, Encoded, Format, FrameKind, Pace, Region};

    use super::{Asked, Coded, Encoder, Repair};
    use crate::{Output, Picture, Settings};

    const WIDTH: usize = 320;
    const HEIGHT: usize = 240;

    #[derive(Default)]
    struct Frames(Mutex<Vec<Encoded>>);

    impl Output for Frames {
        fn frame(&self, frame: Encoded) -> bool {
            self.0.lock().unwrap().push(frame);
            true
        }

        fn failed(&self, problem: String) {
            panic!("{problem}");
        }
    }

    impl Frames {
        fn count(&self) -> usize {
            self.0.lock().unwrap().len()
        }
    }

    fn picture(shift: usize) -> Vec<u8> {
        (0..WIDTH * HEIGHT)
            .flat_map(|at| {
                let (x, y) = (
                    (at % WIDTH + shift).to_le_bytes()[0],
                    (at / WIDTH).to_le_bytes()[0],
                );
                [x, y, x ^ y, 255]
            })
            .collect()
    }

    fn wait_for(frames: &Frames, count: usize) {
        let until = Instant::now() + Duration::from_secs(3);
        while frames.count() < count && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(frames.count() >= count, "the encoder sent no frame in time");
    }

    fn units(data: &[u8], codec: Codec) -> Vec<u8> {
        data.windows(5)
            .filter(|window| window[..4] == [0, 0, 0, 1])
            .map(|window| match codec {
                Codec::H264 => window[4] & 0x1f,
                Codec::Hevc => (window[4] >> 1) & 0x3f,
            })
            .collect()
    }

    fn start(format: Format, bitrate: u32) -> (Arc<Frames>, Encoder) {
        let frames = Arc::new(Frames::default());
        let encoder = Encoder::new(
            Settings {
                format,
                bitrate,
                pace: Pace::Acting,
            },
            Arc::clone(&frames) as Arc<dyn Output>,
        );
        (frames, encoder)
    }

    fn draw(encoder: &mut Encoder, frames: &Frames, pictures: usize) {
        for index in 0..pictures {
            encoder.encode(
                Picture::Pixels {
                    bgra: &picture(index * 8),
                    width: WIDTH,
                    height: HEIGHT,
                },
                None,
                1.0,
            );
            wait_for(frames, frames.count() + 1);
        }
    }

    fn encode(format: Format, pictures: usize) -> Vec<Encoded> {
        let (frames, mut encoder) = start(format, 4_000_000);
        draw(&mut encoder, &frames, pictures);
        drop(encoder);
        std::mem::take(&mut *frames.0.lock().unwrap())
    }

    fn pending_frames() -> (Arc<Frames>, Encoder) {
        let (frames, encoder) = start(Format::default(), 8_000_000);
        {
            let mut slot = encoder.gate.lock();
            let now = Instant::now();
            for number in 1..=2 {
                let choice = slot.rate.repair(true, 256.0 * 240.0, now).unwrap();
                slot.asked.push_back(Asked {
                    number,
                    repair: Repair::Key,
                    choice: Some(choice),
                    region: None,
                });
            }
        }
        (frames, encoder)
    }

    fn surface() -> CFRetained<objc2_io_surface::IOSurfaceRef> {
        use objc2_core_foundation::{CFDictionary, CFNumber};
        use objc2_io_surface::{
            IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight, kIOSurfacePixelFormat,
            kIOSurfaceWidth,
        };

        // SAFETY: these are the framework's immutable property keys.
        let keys = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
            ]
        };
        let values = [321, 241, 4, i64::from(u32::from_be_bytes(*b"BGRA"))].map(CFNumber::new_i64);
        let properties =
            CFDictionary::from_slices(&keys, &values.each_ref().map(std::ops::Deref::deref));
        // SAFETY: the properties describe a single BGRA plane with four bytes per pixel.
        unsafe { IOSurfaceRef::new(properties.as_opaque()) }.unwrap()
    }

    #[test]
    fn replacing_pending_video_releases_only_its_own_read_of_the_local_picture() {
        let a = surface();
        let b = surface();
        let (_, mut video) = pending_frames();
        let (_, mut preview) = pending_frames();
        assert!(!a.is_in_use());
        video.encode(Picture::Pooled(&a), None, 1.0);
        preview.encode(Picture::Pooled(&a), None, 1.0);
        assert!(a.is_in_use());
        video.encode(Picture::Pooled(&b), None, 1.0);
        assert!(a.is_in_use() && b.is_in_use());
        drop(preview);
        assert!(!a.is_in_use());
        assert!(b.is_in_use());
        drop(video);
        assert!(!b.is_in_use());
    }

    #[test]
    fn repair_uses_converted_pixels_without_holding_the_local_surface() {
        let a = surface();
        let frames = Arc::new(Frames::default());
        let mut video = Encoder::stills(Format::default(), Arc::clone(&frames) as Arc<dyn Output>);
        video.encode(Picture::Pooled(&a), None, 1.0);
        wait_for(&frames, 1);
        assert!(!a.is_in_use());
        video.want_key();
        wait_for(&frames, 2);
        let sent = frames.0.lock().unwrap();
        assert_eq!(sent[1].kind, FrameKind::Key);
        assert!(!a.is_in_use());
    }

    fn complete(encoder: &Encoder, number: usize, dropped: bool) {
        let sample = (!dropped).then(|| Coded {
            key: true,
            mark: None,
            data: b"picture".as_slice().into(),
        });
        encoder
            .gate
            .encoded(number, 0, dropped, sample, Codec::H264);
    }

    #[test]
    fn a_late_callback_cannot_publish_a_frame_skipped_by_the_encoder() {
        let (frames, encoder) = pending_frames();
        complete(&encoder, 2, false);
        assert!(encoder.gate.lock().asked.is_empty());
        complete(&encoder, 1, false);
        assert_eq!(frames.count(), 1);
    }

    #[test]
    fn dropping_a_new_submission_keeps_the_previous_frame_in_flight() {
        let (frames, encoder) = pending_frames();
        complete(&encoder, 2, true);
        complete(&encoder, 2, true);
        assert_eq!(encoder.gate.lock().asked.len(), 1);
        complete(&encoder, 1, false);
        assert_eq!(frames.count(), 1);
        assert!(encoder.gate.lock().asked.is_empty());
    }

    #[test]
    fn a_captured_nv12_picture_is_encoded_as_it_is_with_the_region_it_shows() {
        let mut raw = std::ptr::null_mut();
        // SAFETY: the out pointer is valid.
        let status = unsafe {
            CVPixelBufferCreate(
                None,
                WIDTH,
                HEIGHT,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                None,
                std::ptr::NonNull::from(&mut raw),
            )
        };
        assert_eq!(status, 0);
        let buffer = std::ptr::NonNull::new(raw).unwrap();
        // SAFETY: the buffer was just created with a +1 retain count.
        let buffer = unsafe { CFRetained::from_raw(buffer) };
        let frames = Arc::new(Frames::default());
        let mut encoder = Encoder::new(
            Settings {
                format: Format::default(),
                bitrate: 4_000_000,
                pace: Pace::Acting,
            },
            Arc::clone(&frames) as Arc<dyn Output>,
        );
        let region = Region {
            x: 100.0,
            y: 50.0,
            width: 160.0,
            height: 120.0,
        };
        encoder.encode(Picture::Nv12(&buffer), Some(region), 1.0);
        wait_for(&frames, 1);
        let first = frames.0.lock().unwrap()[0].clone();
        assert_eq!(first.kind, FrameKind::Key);
        assert!(units(&first.data, Codec::H264).contains(&7));
        assert_eq!(first.region, Some(region));
    }

    #[test]
    fn each_codec_starts_with_a_keyframe_that_carries_its_parameter_sets() {
        for (codec, sets, key, delta) in [
            (Codec::H264, &[7, 8][..], 5, 1),
            (Codec::Hevc, &[32, 33, 34][..], 19, 1),
        ] {
            let format = Format {
                codec,
                anchors: false,
            };
            let frames = encode(format, 3);
            let first = units(&frames[0].data, codec);
            assert_eq!(frames[0].kind, FrameKind::Key, "{codec:?}");
            assert!(
                sets.iter().all(|set| first.contains(set)),
                "{codec:?}: {first:?}"
            );
            assert!(
                first.contains(&key) || first.contains(&20),
                "{codec:?}: {first:?}"
            );
            for frame in &frames[1..] {
                assert_eq!(frame.kind, FrameKind::Delta, "{codec:?}");
                assert!(units(&frame.data, codec).contains(&delta), "{codec:?}");
            }
        }
    }
}
