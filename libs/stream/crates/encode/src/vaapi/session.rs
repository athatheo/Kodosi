use std::{ffi::c_int, sync::Arc};

use stream::Codec;

use super::{
    ENCODING, Gpu, Taken,
    convert::{self, Converter},
    h264, hevc,
    va::{self, Display, Id, Image, NO_ID, OUT_OF_RANGE, PackedHeader, Status, Surface},
};

const HEADROOM: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) width: usize,
    pub(super) height: usize,
}

impl Shape {
    pub(super) fn coded(self, (width, height): (usize, usize)) -> (usize, usize) {
        (
            self.width.next_multiple_of(width),
            self.height.next_multiple_of(height),
        )
    }

    pub(super) fn crop(self, block: (usize, usize)) -> (usize, usize) {
        let (width, height) = self.coded(block);
        ((width - self.width) / 2, (height - self.height) / 2)
    }
}

pub(super) struct Frame {
    pub(super) key: bool,
    pub(super) number: u32,
    pub(super) idr: u16,
    pub(super) quantizer: u8,
    pub(super) current: Id,
    pub(super) previous: Id,
    pub(super) coded: Id,
}

enum Mode {
    H264(c_int),
    Hevc(hevc::Capabilities),
}

enum Syntax {
    H264(h264::Syntax),
    Hevc(hevc::Syntax),
}

pub(super) const PACKED_SETS: u32 = 1;
pub(super) const PACKED_SLICE: u32 = 3;

pub(super) fn packed(
    display: &Display,
    context: Id,
    kind: u32,
    header: &[u8],
    length: usize,
    buffers: &mut Vec<Id>,
) -> Result<(), Status> {
    let parameters = PackedHeader {
        kind,
        bit_length: u32::try_from(length).map_err(|_| OUT_OF_RANGE)?,
        has_emulation_bytes: 1,
        reserved: [0; 4],
    };
    buffers.push(display.create_parameters(context, va::PACKED_HEADER, &parameters)?);
    buffers.push(display.create_buffer(context, va::PACKED_DATA, header)?);
    Ok(())
}

pub(super) struct Session {
    display: Arc<Display>,
    shape: Shape,
    requested: Codec,
    pub(super) next_mode: usize,
    syntax: Syntax,
    parameters: Vec<Id>,
    encoder_config: Id,
    encoder: Id,
    upload: Option<Upload>,
    reconstructed: [Id; 2],
    coded: Id,
    frames: u32,
    idrs: u16,
    regions: usize,
    pub(super) refined: bool,
}

struct Upload {
    display: Arc<Display>,
    converter: Converter,
    source: Surface,
    picture: Surface,
    image: Image,
}

impl Upload {
    fn new(
        display: &Arc<Display>,
        size: (usize, usize),
        coded: (usize, usize),
    ) -> Result<Self, Status> {
        let converter = Converter::new(display, coded)?;
        let source = Surface::new(display, va::FORMAT_RGB32, va::FOURCC_BGRX, size)?;
        let picture = Surface::nv12(display, coded)?;
        let image = display.derive_image(source.id())?;
        Ok(Self {
            display: Arc::clone(display),
            converter,
            source,
            picture,
            image,
        })
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        self.display.destroy_image(&self.image);
    }
}

impl Session {
    pub(super) fn start(
        gpu: &Gpu,
        requested: Codec,
        (width, height): (usize, usize),
        first: usize,
    ) -> Option<Self> {
        let shape = Shape { width, height };
        // H.264 is supported by every viewer. Keep the requested format
        // separate so a working fallback survives until a resize or format change.
        let hevc = gpu
            .hevc
            .iter()
            .copied()
            .filter(|_| requested == Codec::Hevc)
            .map(Mode::Hevc);
        hevc.chain(gpu.h264.iter().copied().map(Mode::H264))
            .enumerate()
            .skip(first)
            .find_map(|(index, mode)| {
                Self::new(&gpu.display, shape, requested, mode, index + 1).ok()
            })
    }

    fn new(
        display: &Arc<Display>,
        shape: Shape,
        requested: Codec,
        mode: Mode,
        next_mode: usize,
    ) -> Result<Self, Status> {
        let (syntax, profile, entrypoint) = match mode {
            Mode::Hevc(capabilities) => (
                Syntax::Hevc(hevc::Syntax::new(shape, capabilities)?),
                va::HEVC_MAIN,
                capabilities.entrypoint,
            ),
            Mode::H264(entrypoint) => (
                Syntax::H264(h264::Syntax::new(shape)),
                va::H264_HIGH,
                entrypoint,
            ),
        };
        let mut session = Self {
            display: Arc::clone(display),
            shape,
            requested,
            next_mode,
            syntax,
            parameters: Vec::with_capacity(8),
            encoder_config: NO_ID,
            encoder: NO_ID,
            upload: None,
            reconstructed: [NO_ID; 2],
            coded: NO_ID,
            frames: 0,
            idrs: 0,
            regions: 0,
            refined: false,
        };
        session.open(profile, entrypoint)?;
        Ok(session)
    }

    fn coded(&self) -> (usize, usize) {
        let block = match &self.syntax {
            Syntax::H264(_) => (h264::BLOCK, h264::BLOCK),
            Syntax::Hevc(syntax) => syntax.alignment(),
        };
        self.shape.coded(block)
    }

    fn open(&mut self, profile: c_int, entrypoint: c_int) -> Result<(), Status> {
        let display = Arc::clone(&self.display);
        let coded = self.coded();
        self.encoder_config = display.create_config(profile, entrypoint, &ENCODING)?;
        self.reconstructed = display.create_surfaces(va::FORMAT_YUV420, va::FOURCC_NV12, coded)?;
        self.encoder = display.create_context(self.encoder_config, coded, &self.reconstructed)?;
        self.coded = display.create_coded(self.encoder, coded.0 * coded.1 * 3 / 2 + HEADROOM)?;
        // With constant QP, Intel's low-power AVC encoder accepts only
        // three native regions even on drivers advertising more.
        if profile == va::H264_HIGH
            && let Some([value]) = display.attributes(profile, entrypoint, [va::ATTRIBUTE_ROI])
            && value != va::NOT_SUPPORTED
        {
            self.regions = (value as usize & 0xff).min(3);
        }
        Ok(())
    }

    fn size(&self) -> (usize, usize) {
        (self.shape.width, self.shape.height)
    }

    pub(super) fn matches(&self, size: (usize, usize), codec: Codec) -> bool {
        self.size() == size && self.requested == codec
    }

    pub(super) fn codec(&self) -> Codec {
        match self.syntax {
            Syntax::H264(_) => Codec::H264,
            Syntax::Hevc(_) => Codec::Hevc,
        }
    }

    fn load(&mut self, bgra: &[u8], fresh: bool) -> Result<Id, Status> {
        let size = self.size();
        if self.upload.is_none() {
            self.upload = Some(Upload::new(&self.display, size, self.coded())?);
        }
        let Some(upload) = &self.upload else {
            return Err(OUT_OF_RANGE);
        };
        if fresh {
            self.display.write(&upload.image, size, bgra)?;
            upload.converter.convert(
                upload.source.id(),
                convert::whole(size)?,
                upload.picture.id(),
                size,
            )?;
        }
        Ok(upload.picture.id())
    }

    pub(super) fn encode(
        &mut self,
        source: &Taken,
        fresh: bool,
        key: bool,
        quantizer: u8,
        refine: bool,
    ) -> Result<Vec<u8>, Status> {
        self.refined = false;
        let picture = match source {
            Taken::Pixels(pixels) => self.load(&pixels.bgra, fresh)?,
            Taken::Converted(converted) => converted.surface.id(),
        };
        if key {
            self.frames = 0;
            self.idrs = self.idrs.wrapping_add(1);
        }
        let turn = |frames: u32| self.reconstructed[usize::from(frames % 2 == 1)];
        let frame = Frame {
            key,
            number: self.frames,
            idr: self.idrs,
            quantizer,
            current: turn(self.frames),
            previous: turn(self.frames.wrapping_sub(1)),
            coded: self.coded,
        };
        let regions = if refine
            && fresh
            && !key
            && self.regions > 0
            && let Some(ticket) = source.ticket()
        {
            ticket
                .refine(self.regions)
                .into_iter()
                .map(|[x, y, width, height]| va::RegionQuality {
                    rectangle: va::Rectangle {
                        x: x.cast_signed(),
                        y: y.cast_signed(),
                        width,
                        height,
                    },
                    delta: -(quantizer.saturating_sub(19).min(10).cast_signed()),
                    padding: 0,
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let buffers = &mut self.parameters;
        let made = match &self.syntax {
            Syntax::H264(syntax) => syntax.buffers(&self.display, self.encoder, &frame, buffers),
            Syntax::Hevc(syntax) => syntax.buffers(&self.display, self.encoder, &frame, buffers),
        };
        if made.is_ok() && !regions.is_empty() {
            // The driver reads through the pointer during submission, so
            // keep the rectangles alive through render and sync.
            if let Ok(id) = self.display.regions(self.encoder, &regions) {
                buffers.push(id);
                self.refined = true;
            } else {
                self.regions = 0;
            }
        }
        let rendered = made.and_then(|()| self.display.render(self.encoder, picture, buffers));
        for buffer in buffers.drain(..) {
            self.display.destroy_buffer(buffer);
        }
        rendered?;
        self.display.sync(picture)?;
        let data = self.display.read_coded(self.coded)?;
        self.frames = self.frames.wrapping_add(1);
        Ok(data)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let display = &self.display;
        if self.coded != NO_ID {
            display.destroy_buffer(self.coded);
        }
        if self.encoder != NO_ID {
            display.destroy_context(self.encoder);
        }
        if self.reconstructed[0] != NO_ID {
            display.destroy_surfaces(&mut self.reconstructed);
        }
        if self.encoder_config != NO_ID {
            display.destroy_config(self.encoder_config);
        }
    }
}
