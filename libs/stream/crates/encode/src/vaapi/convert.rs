use std::sync::Arc;

use stream::Region;

use super::{
    Gpu,
    session::Shape,
    va::{
        self, ColourProperties, Display, Id, NO_ID, OUT_OF_RANGE, Pipeline, Rectangle, Status,
        Surface,
    },
};
use crate::{Crop, Dmabuf, detail, pixels};

const BT709: u8 = 1;

pub(super) struct Converter {
    display: Arc<Display>,
    config: Id,
    context: Id,
}

impl Converter {
    pub(super) fn new(display: &Arc<Display>, size: (usize, usize)) -> Result<Self, Status> {
        let mut converter = Self {
            display: Arc::clone(display),
            config: display.create_config(va::NO_PROFILE, va::VIDEO_PROCESSING, &[])?,
            context: NO_ID,
        };
        converter.context = display.create_context(converter.config, size, &[])?;
        Ok(converter)
    }

    pub(super) fn convert(
        &self,
        source: Id,
        from: Rectangle,
        target: Id,
        size: (usize, usize),
    ) -> Result<(), Status> {
        let to = whole(size)?;
        // An sRGB source standard makes Mesa convert the transfer curve too, which no viewer undoes.
        let pipeline = Pipeline {
            surface: source,
            surface_region: &raw const from,
            surface_standard: va::STANDARD_BT709,
            output_region: &raw const to,
            output_standard: va::STANDARD_BT709,
            input_colours: ColourProperties {
                range: va::RANGE_FULL,
                ..ColourProperties::default()
            },
            output_colours: ColourProperties {
                range: va::RANGE_LIMITED,
                primaries: BT709,
                transfer: BT709,
                matrix: BT709,
                ..ColourProperties::default()
            },
            ..Pipeline::default()
        };
        let buffer = self
            .display
            .create_parameters(self.context, va::PIPELINE, &pipeline)?;
        let converted = self.display.render(self.context, target, &[buffer]);
        self.display.destroy_buffer(buffer);
        converted
    }
}

impl Drop for Converter {
    fn drop(&mut self) {
        if self.context != NO_ID {
            self.display.destroy_context(self.context);
        }
        self.display.destroy_config(self.config);
    }
}

pub(super) fn whole((width, height): (usize, usize)) -> Result<Rectangle, Status> {
    Ok(Rectangle {
        x: 0,
        y: 0,
        width: u16::try_from(width).map_err(|_| OUT_OF_RANGE)?,
        height: u16::try_from(height).map_err(|_| OUT_OF_RANGE)?,
    })
}

pub(crate) struct Converted {
    pub(crate) surface: Surface,
    pub(crate) size: (usize, usize),
    pub(crate) region: Option<Region>,
    pub(super) ticket: Option<detail::Ticket>,
}

pub(crate) struct Importer {
    display: Arc<Display>,
    block: (usize, usize),
    converter: Option<((usize, usize), Converter)>,
}

impl Importer {
    pub(crate) fn new(gpu: &Gpu) -> Self {
        Self {
            display: Arc::clone(&gpu.display),
            block: gpu.block(),
            converter: None,
        }
    }

    pub(crate) fn import(&self, buffer: &Dmabuf<'_>) -> Option<Surface> {
        Surface::import(&self.display, buffer).ok()
    }

    pub(crate) fn encode(
        &mut self,
        encoder: &pixels::Encoder,
        frame: &Surface,
        crop: Crop,
        (width, height): (usize, usize),
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        let size = (width & !1, height & !1);
        if size.0 < 2 || size.1 < 2 {
            return true;
        }
        let shared = encoder.shared();
        let Ok(from) = rectangle(crop, frame.size()) else {
            return false;
        };
        // The dequeued plane is valid only during this call. A scaled view
        // needs the helper's RGB resizer, not a readback of subsampled NV12.
        let ticket = if encoder.detail.enabled() {
            if (usize::from(from.width), usize::from(from.height)) != size {
                return false;
            }
            match frame.read_bgra(from, |bytes, pitch| {
                if changed == 0.0
                    && pitch == size.0 * 4
                    && encoder.detail.unchanged(size, region, Some(bytes))
                {
                    return Some(None);
                }
                encoder
                    .detail
                    .pixels(bytes, size, pitch, region, changed)
                    .map(Some)
            }) {
                Some(Some(ticket)) => Some(ticket),
                Some(None) => return !pixels::lock(shared).gpu_stopped,
                None => return false,
            }
        } else {
            None
        };
        let coded = Shape {
            width: size.0,
            height: size.1,
        }
        .coded(self.block);
        let reused = {
            let mut slot = pixels::lock(shared);
            if slot.gpu_stopped {
                return false;
            }
            slot.converted
                .take()
                .map(|waiting| waiting.surface)
                .or_else(|| slot.spare_surface.take())
        };
        let target = match reused.filter(|surface| surface.size() == coded) {
            Some(surface) => surface,
            None => match Surface::nv12(&self.display, coded) {
                Ok(surface) => surface,
                Err(_) => return false,
            },
        };
        if self.convert(frame, from, &target, size).is_err() {
            return false;
        }
        let mut slot = pixels::lock(shared);
        if slot.gpu_stopped {
            return false;
        }
        if let Some(waiting) = slot.picture.take()
            && let Some(spare) = Arc::into_inner(waiting.bgra)
        {
            slot.spare = spare;
        }
        slot.converted = Some(Converted {
            surface: target,
            size,
            region,
            ticket,
        });
        slot.changed = (slot.changed + changed).min(1.0);
        drop(slot);
        shared.1.notify_one();
        true
    }

    fn convert(
        &mut self,
        frame: &Surface,
        from: Rectangle,
        target: &Surface,
        size: (usize, usize),
    ) -> Result<(), Status> {
        let surface = target.size();
        if self
            .converter
            .as_ref()
            .is_none_or(|(made, _)| *made != surface)
        {
            self.converter = None;
            self.converter = Some((surface, Converter::new(&self.display, surface)?));
        }
        let Some((_, converter)) = &self.converter else {
            return Err(OUT_OF_RANGE);
        };
        converter.convert(frame.id(), from, target.id(), size)?;
        self.display.sync(target.id())
    }
}

fn rectangle(crop: Crop, (width, height): (usize, usize)) -> Result<Rectangle, Status> {
    let span = |start: f64, length: f64, whole: usize| -> Result<(i16, u16), Status> {
        let whole = f64::from(i16::try_from(whole).map_err(|_| OUT_OF_RANGE)?);
        let first = start.round().clamp(0.0, whole - 1.0);
        let end = (start + length).round().clamp(first + 1.0, whole);
        Ok((first as i16, (end - first) as u16))
    };
    let (x, width) = span(crop.left, crop.width, width)?;
    let (y, height) = span(crop.top, crop.height, height)?;
    Ok(Rectangle {
        x,
        y,
        width,
        height,
    })
}
