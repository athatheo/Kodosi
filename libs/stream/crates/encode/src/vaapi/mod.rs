mod bits;
mod convert;
mod h264;
mod hevc;
mod session;
mod va;

use std::{
    ffi::c_int,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError, Weak},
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

// Check the same combination of features that the encoder will request.
const ENCODING: [va::ConfigAttribute; 3] = [
    va::ConfigAttribute {
        kind: va::ATTRIBUTE_FORMAT,
        value: va::FORMAT_YUV420,
    },
    va::ConfigAttribute {
        kind: va::ATTRIBUTE_RATE_CONTROL,
        value: va::CONSTANT_QUANTIZER,
    },
    va::ConfigAttribute {
        kind: va::ATTRIBUTE_PACKED_HEADERS,
        value: va::PACKED_SEQUENCE | va::PACKED_SLICE,
    },
];

fn modes(
    offered: Vec<c_int>,
    mut attributes: impl FnMut(c_int) -> Option<[u32; ENCODING.len()]>,
) -> impl Iterator<Item = c_int> {
    // Low-power and standard encoders can expose different features on the same GPU.
    [va::ENCODE_LOW_POWER, va::ENCODE]
        .into_iter()
        .filter(move |mode| offered.contains(mode))
        .filter(move |&mode| {
            attributes(mode).is_some_and(|values| {
                values
                    .into_iter()
                    .zip(ENCODING)
                    .all(|(value, required)| value & required.value == required.value)
            })
        })
}

fn probe<T>(
    display: &Display,
    profile: c_int,
    inspect: impl Fn(c_int, va::Id) -> Option<T>,
) -> Option<T> {
    let attributes = |mode| display.attributes(profile, mode, ENCODING.map(|attr| attr.kind));
    modes(display.entrypoints(profile), attributes).find_map(|mode| {
        let config = display.create_config(profile, mode, &ENCODING).ok()?;
        let result = inspect(mode, config);
        display.destroy_config(config);
        result
    })
}

pub(crate) struct Gpu {
    display: Arc<Display>,
    h264: c_int,
    hevc: Option<hevc::Capabilities>,
}

impl Gpu {
    fn open(node: &Path) -> Option<Self> {
        let display = Display::open(node)?;
        if !display
            .entrypoints(va::NO_PROFILE)
            .contains(&va::VIDEO_PROCESSING)
        {
            return None;
        }
        let h264 = probe(&display, va::H264_HIGH, |mode, _| Some(mode))?;
        let hevc = probe(&display, va::HEVC_MAIN, |mode, config| {
            hevc::capabilities(&display, mode, config)
        });
        Some(Self {
            display: Arc::new(display),
            h264,
            hevc,
        })
    }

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

struct Device {
    node: Option<PathBuf>,
    live: Weak<Gpu>,
}

pub(crate) fn open() -> Option<Arc<Gpu>> {
    // Each encoder owns its contexts and surfaces. Share the display only
    // while it is in use. On a cold reopen revalidate the preferred node
    // and its capabilities, then rescan if the device has gone away.
    static DEVICE: Mutex<Device> = Mutex::new(Device {
        node: None,
        live: Weak::new(),
    });
    let mut device = DEVICE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(gpu) = device.live.upgrade() {
        return Some(gpu);
    }
    let gpu = match device.node.as_deref().and_then(Gpu::open) {
        Some(gpu) => gpu,
        None => {
            let (node, gpu) = discover()?;
            device.node = Some(node);
            gpu
        }
    };
    let gpu = Arc::new(gpu);
    device.live = Arc::downgrade(&gpu);
    Some(gpu)
}

fn discover() -> Option<(PathBuf, Gpu)> {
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
    // A session can switch codecs without replacing its imported surfaces.
    // Prefer one device that can do both, preserving node order for ties.
    let mut devices = nodes
        .into_iter()
        .filter_map(|node| Gpu::open(&node).map(|gpu| (node, gpu)));
    let first = devices.next()?;
    if first.1.hevc.is_some() {
        return Some(first);
    }
    Some(devices.find(|(_, gpu)| gpu.hevc.is_some()).unwrap_or(first))
}

pub(crate) fn encodable() -> Option<&'static [Codec]> {
    // The initial capability report and size limit must agree. Each live
    // encoder probes the display it actually opens, even after a failed probe.
    static CODECS: OnceLock<Option<&[Codec]>> = OnceLock::new();
    *CODECS.get_or_init(|| {
        Some(if open()?.hevc.is_some() {
            &[Codec::H264, Codec::Hevc]
        } else {
            &[Codec::H264]
        })
    })
}

pub(crate) fn work(
    gpu: Arc<Gpu>,
    settings: Settings,
    output: &dyn Output,
    shared: &Shared,
) -> bool {
    let now = Instant::now();
    let mut worker = Worker {
        output,
        shared,
        codec: gpu.encodes(settings.format.codec),
        gpu,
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
    gpu: Arc<Gpu>,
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
            self.session = Some(Session::start(&self.gpu, self.codec, size)?);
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

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [c_int; 2] = [va::ENCODE, va::ENCODE_LOW_POWER];
    const SUPPORTED: [u32; 3] = [
        va::FORMAT_YUV420 | va::FORMAT_RGB32,
        va::CONSTANT_QUANTIZER,
        va::PACKED_SLICE | va::PACKED_SEQUENCE,
    ];

    #[test]
    fn prefers_low_power_but_keeps_standard_encoding_for_later_checks() {
        assert!(modes(BOTH.to_vec(), |_| Some(SUPPORTED)).eq(BOTH.into_iter().rev()));
        let mut queried = Vec::new();
        let selected = modes(vec![va::ENCODE, va::VIDEO_PROCESSING], |mode| {
            queried.push(mode);
            Some(SUPPORTED)
        })
        .next();
        assert_eq!(selected, Some(va::ENCODE));
        assert_eq!(queried, [va::ENCODE]);
    }

    #[test]
    fn incomplete_low_power_support_does_not_hide_a_usable_standard_encoder() {
        for missing in [
            None,
            Some([va::FORMAT_RGB32, SUPPORTED[1], SUPPORTED[2]]),
            Some([SUPPORTED[0], va::NOT_SUPPORTED, SUPPORTED[2]]),
            Some([SUPPORTED[0], SUPPORTED[1], va::PACKED_SEQUENCE]),
            Some([SUPPORTED[0], SUPPORTED[1], va::PACKED_SLICE]),
        ] {
            let attributes = |mode| {
                if mode == va::ENCODE {
                    Some(SUPPORTED)
                } else {
                    missing
                }
            };
            assert_eq!(modes(BOTH.to_vec(), attributes).next(), Some(va::ENCODE));
            assert_eq!(modes(vec![va::ENCODE_LOW_POWER], attributes).next(), None);
        }
    }
}
