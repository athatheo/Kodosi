//! A buffer that PipeWire lends, and what it holds.

use std::{os::fd::BorrowedFd, ptr::NonNull};

use pipewire::{spa::sys as spa_sys, sys as pw_sys};
use stream_encode::{Crop, Dmabuf};

use super::{
    frames::{LARGEST_POINTER, unpremultiplied},
    params::LINEAR,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct Format {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) red_first: bool,
    pub(super) linear: bool,
}

pub(super) enum Image<'a> {
    Black,
    Dma(Dmabuf<'a>),
    NeedsCopy,
    Pixels(&'a [u8], u32),
}

pub(super) struct Lent<'b> {
    buffer: &'b spa_sys::spa_buffer,
}

impl Lent<'_> {
    /// # Safety
    ///
    /// `buffer` is dequeued. Release the result before requeuing `buffer`.
    pub(super) unsafe fn of(buffer: NonNull<pw_sys::pw_buffer>) -> Self {
        // SAFETY: a dequeued `pw_buffer` points to its `spa_buffer` until it is queued back.
        let buffer = unsafe { &*buffer.as_ref().buffer };
        Self { buffer }
    }

    fn data(&self) -> Option<&spa_sys::spa_data> {
        if self.buffer.n_datas == 0 || self.buffer.datas.is_null() {
            return None;
        }
        // SAFETY: `datas` is non-null and points to at least one `spa_data`.
        Some(unsafe { &*self.buffer.datas })
    }

    fn meta(&self, kind: u32) -> Option<(NonNull<u8>, usize)> {
        let buffer = std::ptr::from_ref(self.buffer).cast_mut();
        // SAFETY: the buffer is valid, and the lookup only reads it.
        let meta = unsafe { spa_sys::spa_buffer_find_meta(buffer, kind).as_ref() }?;
        let data = NonNull::new(meta.data.cast::<u8>())?;
        Some((data, usize::try_from(meta.size).ok()?))
    }

    pub(super) fn video(&self, format: Format) -> Option<Image<'_>> {
        let flags = self
            .meta(spa_sys::SPA_META_Header)
            .filter(|(_, size)| *size >= size_of::<spa_sys::spa_meta_header>())
            .map_or(0, |(header, _)| {
                // SAFETY: the metadata holds a header.
                unsafe { read::<spa_sys::spa_meta_header>(header, 0) }.flags
            });
        let data = self.data()?;
        // SAFETY: the descriptor lives for the duration of the dequeued buffer.
        let chunk = unsafe { data.chunk.as_ref() }?;
        if flags & spa_sys::SPA_META_HEADER_FLAG_CORRUPTED != 0
            || chunk.flags & spa_sys::SPA_CHUNK_FLAG_CORRUPTED.cast_signed() != 0
        {
            return None;
        }
        if flags & spa_sys::SPA_META_HEADER_FLAG_GAP != 0
            || chunk.flags & spa_sys::SPA_CHUNK_FLAG_EMPTY.cast_signed() != 0
        {
            return Some(Image::Black);
        }
        // PipeWire permits both byte counts to be zero for DMA-BUF. Only import a
        // known layout. Do not interpret a tiled plane as mapped BGRA.
        if data.type_ == spa_sys::SPA_DATA_DmaBuf {
            let pitch = u32::try_from(chunk.stride).unwrap_or_default();
            let Ok(fd) = i32::try_from(data.fd) else {
                return Some(Image::NeedsCopy);
            };
            if !format.linear || fd < 0 || pitch < format.width.saturating_mul(4) {
                return Some(Image::NeedsCopy);
            }
            return Some(Image::Dma(Dmabuf {
                // SAFETY: the stream keeps this descriptor open until the buffer is returned.
                fd: unsafe { BorrowedFd::borrow_raw(fd) },
                width: format.width,
                height: format.height,
                offset: chunk.offset,
                pitch,
                modifier: LINEAR,
                red_first: format.red_first,
            }));
        }
        if !matches!(
            data.type_,
            spa_sys::SPA_DATA_MemFd | spa_sys::SPA_DATA_MemPtr
        ) || data.data.is_null()
        {
            return None;
        }
        let row = format.width.checked_mul(4)?;
        let stride = match chunk.stride {
            0 => row,
            stride => u32::try_from(stride).ok()?,
        };
        let length = stride.checked_mul(format.height)?;
        let offset = chunk.offset.checked_rem(data.maxsize)?;
        if stride < row
            || !stride.is_multiple_of(4)
            || length > chunk.size
            || length > data.maxsize - offset
        {
            return None;
        }
        // SAFETY: the full image is within both the valid chunk and the mapping.
        let pixels = unsafe {
            std::slice::from_raw_parts(data.data.cast::<u8>().add(offset as usize), length as usize)
        };
        Some(Image::Pixels(pixels, stride / 4))
    }

    pub(super) fn changed(&self, format: Format, crop: Crop, target: (u32, u32)) -> Option<f64> {
        let Some((regions, size)) = self.meta(spa_sys::SPA_META_VideoDamage) else {
            return Some(1.0);
        };
        let bytes = size_of::<spa_sys::spa_meta_region>();
        if size == 0 || !size.is_multiple_of(bytes) {
            return Some(1.0);
        }
        let mut area = 0.0;
        let mut edge = false;
        for index in 0..size / bytes {
            // SAFETY: the metadata holds this complete rectangle.
            let region = unsafe { read::<spa_sys::spa_meta_region>(regions, index * bytes) }.region;
            if region.size.width == 0 || region.size.height == 0 {
                if index == 0 {
                    return Some(0.0);
                }
                break;
            }
            let x = f64::from(region.position.x);
            let y = f64::from(region.position.y);
            let right = x + f64::from(region.size.width);
            let bottom = y + f64::from(region.size.height);
            if x < 0.0
                || y < 0.0
                || right > f64::from(format.width)
                || bottom > f64::from(format.height)
            {
                return Some(1.0);
            }
            let width = right.min(crop.left + crop.width) - x.max(crop.left);
            let height = bottom.min(crop.top + crop.height) - y.max(crop.top);
            if width > 0.0 && height > 0.0 {
                area = width.mul_add(height, area);
            } else if width >= -(crop.width / f64::from(target.0)).max(1.0)
                && height >= -(crop.height / f64::from(target.1)).max(1.0)
            {
                edge = true;
            }
        }
        (edge || area > 0.0).then(|| (area / (crop.width * crop.height)).min(1.0))
    }

    pub(super) fn cursor(&self) -> Option<Found<'_>> {
        let (meta, size) = self.meta(spa_sys::SPA_META_Cursor)?;
        if size < size_of::<spa_sys::spa_meta_cursor>() {
            return None;
        }
        // SAFETY: the metadata holds a cursor.
        let cursor = unsafe { read::<spa_sys::spa_meta_cursor>(meta, 0) };
        if cursor.id == 0 {
            return Some(Found {
                at: None,
                picture: None,
            });
        }
        let at = (f64::from(cursor.position.x), f64::from(cursor.position.y));
        let picture = bitmap(meta, size, &cursor).map(|(pixels, format, width, height)| Bitmap {
            pixels,
            format,
            width,
            height,
            hotspot: (f64::from(cursor.hotspot.x), f64::from(cursor.hotspot.y)),
        });
        Some(Found {
            at: Some(at),
            picture,
        })
    }
}

/// # Safety
///
/// The metadata holds a `T` at `offset`.
unsafe fn read<T>(meta: NonNull<u8>, offset: usize) -> T {
    // SAFETY: the caller guarantees that the metadata holds a `T` at `offset`.
    unsafe { meta.as_ptr().add(offset).cast::<T>().read_unaligned() }
}

fn bitmap<'m>(
    meta: NonNull<u8>,
    size: usize,
    cursor: &spa_sys::spa_meta_cursor,
) -> Option<(&'m [u8], u32, u32, u32)> {
    let offset = usize::try_from(cursor.bitmap_offset).ok()?;
    if offset < size_of::<spa_sys::spa_meta_cursor>()
        || offset.checked_add(size_of::<spa_sys::spa_meta_bitmap>())? > size
    {
        return None;
    }
    // SAFETY: the bitmap's header lies within the metadata.
    let bitmap = unsafe { read::<spa_sys::spa_meta_bitmap>(meta, offset) };
    let (width, height) = (bitmap.size.width, bitmap.size.height);
    let stride = usize::try_from(bitmap.stride).ok()?;
    let start = offset.checked_add(usize::try_from(bitmap.offset).ok()?)?;
    let row = usize::try_from(width).ok()?.checked_mul(4)?;
    let length = stride.checked_mul(usize::try_from(height).ok()?)?;
    if width == 0
        || height == 0
        || stride < row
        || start.checked_add(length)? > size
        || width > u32::from(LARGEST_POINTER)
        || height > u32::from(LARGEST_POINTER)
    {
        return None;
    }
    // SAFETY: the bitmap's pixels lie within the metadata.
    let pixels = unsafe { std::slice::from_raw_parts(meta.as_ptr().add(start), length) };
    Some((pixels, bitmap.format, width, height))
}

pub(super) struct Found<'b> {
    pub(super) at: Option<(f64, f64)>,
    pub(super) picture: Option<Bitmap<'b>>,
}

pub(super) struct Bitmap<'b> {
    pixels: &'b [u8],
    format: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) hotspot: (f64, f64),
}

impl Bitmap<'_> {
    /// The colours without their alpha in them.
    pub(super) fn straight(&self) -> Option<Vec<u8>> {
        let order: [usize; 4] = match self.format {
            spa_sys::SPA_VIDEO_FORMAT_RGBA => [0, 1, 2, 3],
            spa_sys::SPA_VIDEO_FORMAT_BGRA => [2, 1, 0, 3],
            spa_sys::SPA_VIDEO_FORMAT_ARGB => [1, 2, 3, 0],
            spa_sys::SPA_VIDEO_FORMAT_ABGR => [3, 2, 1, 0],
            _ => return None,
        };
        let width = usize::try_from(self.width).ok()?;
        let height = usize::try_from(self.height).ok()?;
        let stride = self.pixels.len() / height;
        let mut rgba = Vec::with_capacity(width * height * 4);
        for row in self.pixels.chunks_exact(stride).take(height) {
            for pixel in row[..width * 4].as_chunks::<4>().0 {
                let alpha = pixel[order[3]];
                for channel in &order[..3] {
                    rgba.push(unpremultiplied(pixel[*channel], alpha));
                }
                rgba.push(alpha);
            }
        }
        Some(rgba)
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsRawFd as _;

    use super::*;

    const FRAME: Format = Format {
        width: 2,
        height: 2,
        red_first: false,
        linear: true,
    };

    fn with_plane(kind: u32, mut chunk: spa_sys::spa_chunk, check: impl FnOnce(Lent<'_>)) {
        let file = std::fs::File::open("/dev/null").unwrap();
        let mut bytes = [0_u8; 32];
        let mut data = spa_sys::spa_data {
            type_: kind,
            flags: 0,
            fd: i64::from(file.as_raw_fd()),
            mapoffset: 0,
            maxsize: if kind == spa_sys::SPA_DATA_DmaBuf {
                0
            } else {
                32
            },
            data: bytes.as_mut_ptr().cast(),
            chunk: &raw mut chunk,
        };
        let buffer = spa_sys::spa_buffer {
            n_metas: 0,
            n_datas: 1,
            metas: std::ptr::null_mut(),
            datas: &raw mut data,
        };
        check(Lent { buffer: &buffer });
    }

    #[test]
    fn a_mapped_picture_must_fit_at_its_offset_with_valid_rows() {
        for (offset, stride, size, valid) in [
            (0, 8, 16, true),
            (16, 8, 16, true),
            (17, 8, 16, false),
            (33, 0, 16, true),
            (0, -8, 16, false),
            (0, 4, 16, false),
            (0, 9, 18, false),
            (0, 12, 24, true),
            (0, 12, 16, false),
        ] {
            let chunk = spa_sys::spa_chunk {
                offset,
                size,
                stride,
                flags: 0,
            };
            with_plane(spa_sys::SPA_DATA_MemPtr, chunk, |lent| {
                assert_eq!(
                    matches!(lent.video(FRAME), Some(Image::Pixels(_, _))),
                    valid,
                    "{chunk:?}"
                );
            });
        }
    }
}
