mod convert;
mod session;

use std::{
    collections::VecDeque,
    ptr::NonNull,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    thread::JoinHandle,
    time::Instant,
};

use objc2_core_foundation::CFRetained;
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

#[derive(Clone)]
struct Buffer {
    picture: CFRetained<CVPixelBuffer>,
    region: Option<Region>,
}

// SAFETY: Core Video retains buffers atomically, and nothing writes a picture the encoder has.
unsafe impl Send for Buffer {}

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
    picture: Option<Buffer>,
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
        let nv12 = match picture {
            Picture::Nv12(buffer) => {
                // SAFETY: the caller passes a valid `CVPixelBufferRef`, which this retains.
                let Some(buffer) = NonNull::new(buffer.cast::<CVPixelBuffer>())
                    .map(|buffer| unsafe { CFRetained::retain(buffer) })
                else {
                    return;
                };
                Ok(buffer)
            }
            Picture::Surface(surface) => {
                let Some(converter) = self.converter() else {
                    return;
                };
                // SAFETY: the caller passes an `IOSurfaceRef` that is valid during this call.
                let Some(surface) = (unsafe { surface.cast::<IOSurfaceRef>().as_ref() }) else {
                    return;
                };
                let (width, height) = (surface.width() & !1, surface.height() & !1);
                if width < 2 || height < 2 {
                    return;
                }
                converter.surface(surface, width, height)
            }
            Picture::Pixels {
                bgra,
                width,
                height,
            } => {
                let (even_width, even_height) = (width & !1, height & !1);
                if even_width < 2 || even_height < 2 {
                    return;
                }
                let Some(converter) = self.converter() else {
                    return;
                };
                converter.pixels(bgra, even_width, even_height, width * 4)
            }
        };
        match nv12 {
            Ok(picture) => self.gate.change(|slot| {
                slot.picture = Some(Buffer { picture, region });
                slot.changed = (slot.changed + changed).min(1.0);
                slot.drawn_at = Instant::now();
                slot.retry_at = None;
            }),
            Err(problem) => self.gate.fail(problem),
        }
    }

    fn converter(&mut self) -> Option<&mut Converter> {
        if self.converter.is_none() {
            match Converter::new() {
                Ok(converter) => self.converter = Some(converter),
                Err(problem) => self.gate.fail(problem),
            }
        }
        self.converter.as_mut()
    }

    pub(crate) fn want_key(&self) {
        self.gate.change(|slot| slot.repair = Repair::Key);
    }

    pub(crate) fn recover(&self) {
        self.gate
            .change(|slot| slot.repair = slot.repair.max(Repair::Recover));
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

enum Job {
    Encode(Buffer),
    Again(Buffer),
}

enum Making {
    New,
    Repair,
    Pass,
}

struct Submission {
    job: Job,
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
    let (buffer, making) = match (&slot.picture, last) {
        (Some(picture), _) => (picture.clone(), Making::New),
        (None, Some(last)) if repair_due => (last.clone(), Making::Repair),
        (None, Some(last)) if !stills && slot.retry_at.is_none() => (last.clone(), Making::Pass),
        _ => return Err(slot.retry_at.filter(|at| *at > now)),
    };
    let (width, height) = (
        CVPixelBufferGetWidth(&buffer.picture),
        CVPixelBufferGetHeight(&buffer.picture),
    );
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
    let job = if slot.picture.take().is_some() {
        slot.changed = 0.0;
        Job::Encode(buffer)
    } else {
        Job::Again(buffer)
    };
    if retry_due {
        slot.retry_at = None;
    }
    slot.repair = Repair::None;
    Ok(Submission {
        job,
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
    let mut submitted: usize = 0;
    while let Some(submission) = next(gate, last.as_ref(), session.as_ref().map(Session::shape)) {
        let (Job::Encode(buffer) | Job::Again(buffer)) = &submission.job;
        let picture = &buffer.picture;
        if submission.restart {
            session = None;
            let (width, height) = (
                CVPixelBufferGetWidth(picture),
                CVPixelBufferGetHeight(picture),
            );
            match Session::start(width, height, submission.format, gate) {
                Ok(started) => session = Some(started),
                Err(problem) => {
                    if let Some(choice) = submission.choice {
                        gate.change(|slot| slot.rate.coded(choice, 0, Instant::now()));
                    }
                    gate.fail(problem);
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
        if let Job::Encode(picture) = submission.job {
            last = Some(picture);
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
        encoder.encode(
            Picture::Nv12(CFRetained::as_ptr(&buffer).as_ptr().cast()),
            Some(region),
            1.0,
        );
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
