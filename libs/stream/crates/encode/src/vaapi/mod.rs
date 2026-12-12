mod bits;
mod convert;
mod h264;
mod hevc;
mod session;
mod va;

use std::{
    ffi::c_int,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Instant,
};

use bytes::Bytes;
use stream::{Codec, Encoded, FrameKind, Region};

pub(crate) use self::{
    convert::{Converted, Importer},
    va::Surface,
};
use self::{session::Session, va::Display};
use crate::{
    Output, Pace, Settings,
    pixels::{self, Pixels, Shared, Slot},
    rate::{self, Choice, Rate, SETTLED},
    retry_after,
};

struct Gpu {
    node: PathBuf,
    h264: c_int,
    hevc: Option<hevc::Capabilities>,
}

impl Gpu {
    fn encodes(&self, codec: Codec) -> Codec {
        match codec {
            Codec::Hevc if self.hevc.is_some() => Codec::Hevc,
            _ => Codec::H264,
        }
    }

    fn block(&self) -> (usize, usize) {
        let h264 = (h264::BLOCK, h264::BLOCK);
        self.hevc.map_or(h264, |hevc| {
            let block = hevc.block();
            (block.0.max(h264.0), block.1.max(h264.1))
        })
    }
}

fn gpu() -> Option<&'static Gpu> {
    static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| {
        let mut nodes: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("renderD"))
            })
            .collect();
        nodes.sort();
        nodes.into_iter().find_map(|node| {
            let display = Display::open(&node)?;
            let converts = display
                .entrypoints(va::NO_PROFILE)
                .contains(&va::VIDEO_PROCESSING);
            let h264 = h264::entrypoint(&display).filter(|_| converts)?;
            let hevc = hevc::capabilities(&display);
            Some(Gpu { node, h264, hevc })
        })
    })
    .as_ref()
}

pub(crate) fn encodable() -> Option<Vec<Codec>> {
    let gpu = gpu()?;
    let mut codecs = vec![Codec::H264];
    if gpu.hevc.is_some() {
        codecs.push(Codec::Hevc);
    }
    Some(codecs)
}

pub(crate) fn open() -> Option<Arc<Display>> {
    gpu().and_then(|gpu| Display::open(&gpu.node)).map(Arc::new)
}

pub(crate) fn work(
    display: Arc<Display>,
    settings: Settings,
    output: &dyn Output,
    shared: &Shared,
) -> bool {
    let Some(gpu) = gpu() else {
        return false;
    };
    let now = Instant::now();
    let mut worker = Worker {
        output,
        shared,
        gpu,
        display,
        codec: gpu.encodes(settings.format.codec),
        session: None,
        last: None,
        bitrate: settings.bitrate,
        pace: settings.pace,
        rate: Rate::new(settings.bitrate, settings.pace, now),
        drawn_at: now,
        repair: false,
        retry_at: None,
        refusals: 0,
    };
    while let Some(job) = worker.next() {
        if worker.code(job).is_err() {
            if !give_back(shared, worker.last.take(), worker.bitrate, worker.pace) {
                output.redraw();
            }
            return false;
        }
    }
    true
}

fn give_back(shared: &Shared, last: Option<Taken>, bitrate: u32, pace: Pace) -> bool {
    let mut slot = pixels::lock(shared);
    slot.gpu_stopped = true;
    slot.converted = None;
    slot.spare_surface = None;
    if let Some(Taken::Pixels(picture)) = last
        && slot.picture.is_none()
    {
        slot.picture = Some(picture);
    }
    slot.changed = 1.0;
    slot.bitrate.get_or_insert(bitrate);
    slot.pace.get_or_insert(pace);
    slot.picture.is_some()
}

enum Taken {
    Pixels(Pixels),
    Converted(Converted),
}

impl Taken {
    fn size(&self) -> (usize, usize) {
        match self {
            Self::Pixels(pixels) => (pixels.width, pixels.height),
            Self::Converted(converted) => converted.size,
        }
    }

    const fn region(&self) -> Option<Region> {
        match self {
            Self::Pixels(pixels) => pixels.region,
            Self::Converted(converted) => converted.region,
        }
    }

    fn waiting(slot: &Slot) -> Option<(usize, usize)> {
        slot.picture
            .as_ref()
            .map(|pixels| (pixels.width, pixels.height))
            .or_else(|| slot.converted.as_ref().map(|converted| converted.size))
    }

    fn take(slot: &mut Slot) -> Option<Self> {
        slot.picture
            .take()
            .map(Self::Pixels)
            .or_else(|| slot.converted.take().map(Self::Converted))
    }

    fn spare(self, slot: &mut Slot) {
        match self {
            Self::Pixels(pixels) => slot.spare = pixels.bgra,
            Self::Converted(converted) => slot.spare_surface = Some(converted.surface),
        }
    }
}

struct Job {
    picture: Option<Taken>,
    key: bool,
    choice: Choice,
}

struct Worker<'a> {
    output: &'a dyn Output,
    shared: &'a Shared,
    gpu: &'static Gpu,
    display: Arc<Display>,
    codec: Codec,
    session: Option<Session>,
    last: Option<Taken>,
    bitrate: u32,
    pace: Pace,
    rate: Rate,
    drawn_at: Instant,
    repair: bool,
    retry_at: Option<Instant>,
    refusals: u32,
}

impl Worker<'_> {
    fn next(&mut self) -> Option<Job> {
        let shared = self.shared;
        let mut slot = pixels::lock(shared);
        loop {
            if slot.stop {
                return None;
            }
            let now = Instant::now();
            if let Some(bitrate) = slot.bitrate.take() {
                self.bitrate = bitrate;
                self.rate.set_bitrate(bitrate, now);
            }
            if let Some(pace) = slot.pace.take() {
                self.pace = pace;
                self.rate.set_pace(pace);
            }
            self.repair |= std::mem::take(&mut slot.key);
            if let Some(format) = slot.format.take() {
                self.codec = self.gpu.encodes(format.codec);
            }
            match self.plan(&mut slot, now) {
                Ok(job) => return Some(job),
                Err(wake) => slot = pixels::wait(shared, slot, wake),
            }
        }
    }

    fn plan(&mut self, slot: &mut Slot, now: Instant) -> Result<Job, Option<Instant>> {
        let retry_due = self.retry_at.is_some_and(|at| at <= now);
        let repair_due = retry_due || (self.retry_at.is_none() && self.repair);
        let waiting = Taken::waiting(slot);
        let Some(size) = waiting.or_else(|| self.last.as_ref().map(Taken::size)) else {
            return Err(None);
        };
        let current = self
            .session
            .as_ref()
            .map(|session| (session.size(), session.codec()));
        let key = self.repair || current != Some((size, self.codec));
        let pixels = rate::pixels(size.0, size.1);
        let choice = if waiting.is_some() {
            self.rate.picture(slot.changed, key, pixels, now)
        } else if repair_due {
            self.rate.repair(true, pixels, now)
        } else if self.retry_at.is_some() {
            return Err(self.retry_at);
        } else {
            let settled = self.drawn_at + SETTLED;
            if self.rate.sharp() {
                return Err(None);
            }
            if now < settled {
                return Err(Some(settled));
            }
            self.rate.pass(pixels, now).ok_or(None)?
        }
        .map_err(Some)?;
        let picture = Taken::take(slot);
        if picture.is_some() {
            slot.changed = 0.0;
        }
        if retry_due || picture.is_some() {
            self.retry_at = None;
        }
        self.repair = false;
        Ok(Job {
            picture,
            key,
            choice,
        })
    }

    fn code(&mut self, job: Job) -> Result<(), va::Status> {
        let fresh = job.picture.is_some();
        if let Some(picture) = job.picture {
            if let Some(shown) = self.last.replace(picture) {
                shown.spare(&mut pixels::lock(self.shared));
            }
            self.drawn_at = Instant::now();
        }
        let Some(last) = &self.last else {
            return Ok(());
        };
        let size = last.size();
        let region = last.region();
        let stale = self
            .session
            .as_ref()
            .is_none_or(|session| (session.size(), session.codec()) != (size, self.codec));
        if stale {
            self.session = None;
            self.session = Some(Session::start(&self.display, self.gpu, self.codec, size)?);
        }
        let (Some(session), Some(last)) = (&mut self.session, &self.last) else {
            return Ok(());
        };
        let picture = match last {
            Taken::Pixels(pixels) => {
                if fresh || stale {
                    session.load(&pixels.bgra)?;
                }
                session.loaded()?
            }
            Taken::Converted(converted) => converted.surface.id(),
        };
        let codec = session.codec();
        let data = session.encode(picture, job.key, job.choice.quantizer)?;
        let size = data.len();
        let taken = self.output.frame(Encoded {
            codec,
            kind: if job.key {
                FrameKind::Key
            } else {
                FrameKind::Delta
            },
            mark: None,
            region,
            data: Bytes::from(data),
        });
        self.rate
            .coded(job.choice, if taken { size } else { 0 }, Instant::now());
        if taken {
            self.refusals = 0;
        } else {
            self.refusals += 1;
            self.repair = true;
            self.retry_at = Some(Instant::now() + retry_after(self.refusals));
        }
        Ok(())
    }
}
