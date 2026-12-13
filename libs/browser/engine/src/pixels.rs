//! Local offscreen presentation. The host tells only a local viewer which
//! engine process owns the mapping. Remote viewers continue to use the encoder.
use std::{
    io,
    ops::Range,
    ptr::NonNull,
    sync::atomic::{AtomicU32, Ordering},
};

use shared_browser::link::FromEngine;

use crate::link::Link;

pub(crate) struct Layer {
    pub tab: Option<i64>,
    window: i64,
    link: Link,
    surface: Option<Surface>,
}

impl Layer {
    pub(crate) fn new(window: i64, link: Link) -> Result<Self, String> {
        Ok(Self {
            tab: None,
            window,
            link,
            surface: None,
        })
    }

    pub(crate) fn select(&mut self, tab: Option<i64>) {
        if self.tab != tab {
            self.invalidate();
            self.tab = tab;
        }
    }

    pub(crate) fn invalidate(&mut self) {
        if let Some(surface) = &mut self.surface {
            surface.previous = None;
        }
    }

    pub(crate) fn draw_pixels(
        &mut self,
        pixels: &[u8],
        width: usize,
        height: usize,
        rows: Range<usize>,
    ) {
        let changed = self
            .surface
            .as_ref()
            .is_none_or(|old| old.size != (width, height));
        if changed {
            // Keep the previous mapping alive through allocation so a resize always
            // gets a different descriptor, even when the viewer skips a repaint.
            match Surface::new(width, height) {
                Ok(surface) => self.surface = Some(surface),
                Err(error) => {
                    self.tab = None;
                    self.link.send(&FromEngine::NoLayer {
                        window: self.window,
                        problem: error.to_string(),
                    });
                    return;
                }
            }
        }
        if let Some(surface) = self.surface.as_mut()
            && surface.paint(pixels, rows)
        {
            // Send after the release store. The link keeps only the latest
            // notification per window, including a resize that overtakes it.
            self.link.send(&FromEngine::Layer {
                window: self.window,
                context: surface.mapping.context(),
                revision: surface.revision,
            });
        }
    }
}

// Shared with BrowserSurface.cpp. A fixed header and two full BGRA slots.
// The writer never waits for the viewer. The viewer rechecks the generation
// after copying and discards a frame if the writer has lapped it.
#[repr(C)]
struct Header {
    magic: u32,
    width: u16,
    height: u16,
    revision: u32,
    generation: AtomicU32,
    // Start (low 16 bits) and exclusive end of this paint, per slot. A
    // viewer that misses a generation reads the entire published slot.
    rows: [AtomicU32; 2],
}

const _: () = assert!(size_of::<Header>() == 24);

// File descriptors and handles can be reused by a different window before
// Qt opens them. Give each allocation a distinct identity in this process.
static NEXT_REVISION: AtomicU32 = AtomicU32::new(1);

struct Surface {
    mapping: Mapping,
    revision: u32,
    size: (usize, usize),
    previous: Option<Range<usize>>,
}

impl Surface {
    fn new(width: usize, height: usize) -> io::Result<Self> {
        if width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || width * height > 4096 * 2304
        {
            return Err(io::Error::other("invalid browser surface size"));
        }
        let mapping = Mapping::new(size_of::<Header>() + width * height * 8)?;
        let revision = NEXT_REVISION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| io::Error::other("browser surface revision exhausted"))?;
        // SAFETY: a new page-aligned mapping has room for the header and both slots.
        unsafe {
            mapping.view.cast::<Header>().as_ptr().write(Header {
                magic: u32::from_le_bytes(*b"KBG3"),
                width: width as u16,
                height: height as u16,
                revision,
                generation: AtomicU32::new(0),
                rows: [const { AtomicU32::new(0) }; 2],
            })
        };
        Ok(Self {
            mapping,
            revision,
            size: (width, height),
            previous: None,
        })
    }

    fn paint(&mut self, pixels: &[u8], rows: Range<usize>) -> bool {
        let bytes = self.size.0 * self.size.1 * 4;
        if pixels.len() != bytes {
            return false;
        }
        // SAFETY: the header remains initialized and mapped for the lifetime of self.
        let header = unsafe { self.mapping.view.cast::<Header>().as_ref() };
        let generation = header.generation.load(Ordering::Relaxed).wrapping_add(1);
        let slot = generation as usize & 1;
        let start = size_of::<Header>() + slot * bytes;
        // The inactive slot is two paints behind. Both slots must get a full
        // picture after a resize, tab switch or skipped paint.
        let height = self.size.1;
        let changed = if self.previous.is_some() && rows.start < rows.end && rows.end <= height {
            rows
        } else {
            0..height
        };
        let prior = self.previous.replace(changed.clone()).unwrap_or(0..height);
        let stride = self.size.0 * 4;
        let copy = |first: usize, end: usize| {
            let offset = first * stride;
            let source = &pixels[offset..end * stride];
            // SAFETY: the checked slice has the same offsets in the inactive
            // slot. The CEF UI thread is its only writer.
            unsafe {
                self.mapping
                    .view
                    .as_ptr()
                    .add(start + offset)
                    .copy_from_nonoverlapping(source.as_ptr(), source.len())
            }
        };
        if prior.end < changed.start || changed.end < prior.start {
            copy(prior.start, prior.end);
            copy(changed.start, changed.end);
        } else {
            copy(prior.start.min(changed.start), prior.end.max(changed.end));
        }
        header.rows[slot].store(
            (changed.start | (changed.end << 16)) as u32,
            Ordering::Relaxed,
        );
        header.generation.store(generation, Ordering::Release);
        true
    }
}

struct Mapping {
    view: NonNull<u8>,
    #[cfg(target_os = "linux")]
    file: std::fs::File,
    #[cfg(target_os = "linux")]
    length: usize,
    #[cfg(windows)]
    handle: std::os::windows::io::OwnedHandle,
}

#[cfg(target_os = "linux")]
impl Mapping {
    fn new(length: usize) -> io::Result<Self> {
        use std::os::fd::FromRawFd;
        // SAFETY: the name is terminated and a successful call returns a new descriptor.
        let fd = unsafe {
            libc::memfd_create(
                c"kodosi-browser".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: this is the sole owner of the new descriptor.
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        file.set_len(length as u64)?;
        // SAFETY: fd is open. Freeze the size before another process can map it.
        if unsafe {
            libc::fcntl(
                fd,
                libc::F_ADD_SEALS,
                libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL,
            )
        } < 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the anonymous file has exactly length bytes and is kept alive by self.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_WRITE | libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let view = NonNull::new(address.cast()).ok_or_else(|| io::Error::other("no mapping"))?;
        Ok(Self { view, file, length })
    }

    fn context(&self) -> u32 {
        use std::os::fd::AsRawFd;
        self.file.as_raw_fd() as u32
    }
}

#[cfg(target_os = "linux")]
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: this is the mapping created in new, released exactly once.
        unsafe { libc::munmap(self.view.as_ptr().cast(), self.length) };
    }
}

#[cfg(windows)]
impl Mapping {
    fn new(length: usize) -> io::Result<Self> {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Memory::*};
        // SAFETY: create an unnamed pagefile mapping. The bounded length fits a DWORD.
        let raw = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                length as u32,
                std::ptr::null(),
            )
        };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the new mapping handle has one owner and is closed on error or drop.
        let handle = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(raw) };
        // SAFETY: the requested range fits the mapping and its protection.
        let mapped = unsafe { MapViewOfFile(raw, FILE_MAP_WRITE, 0, 0, length) };
        let view = NonNull::new(mapped.Value.cast()).ok_or_else(io::Error::last_os_error)?;
        Ok(Self { view, handle })
    }

    fn context(&self) -> u32 {
        use std::os::windows::io::AsRawHandle;
        // Windows uses the low 32 bits of a shared kernel handle across processes.
        self.handle.as_raw_handle() as usize as u32
    }
}

#[cfg(windows)]
impl Drop for Mapping {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        // SAFETY: this is the view created in new, released once before its handle.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view.as_ptr().cast(),
            })
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternating_slots_include_changes_from_the_previous_paint() {
        let mut surface = Surface::new(16, 32).unwrap();
        let mut image = vec![0x41; 16 * 32 * 4];
        let mut viewer = vec![0; image.len()];
        for row in [1, 7, 4, 21, 6, 18, 20, 25] {
            if row == 18 {
                image.fill(0x22);
                surface.previous = None;
            }
            image[row * 64] = u8::try_from(row).unwrap();
            assert!(surface.paint(&image, row..row + 1));
            // SAFETY: this test owns the mapping and checks the published slot before writing again.
            let header = unsafe { surface.mapping.view.cast::<Header>().as_ref() };
            let slot = header.generation.load(Ordering::Acquire) as usize & 1;
            let offset = size_of::<Header>() + slot * image.len();
            // SAFETY: each slot holds one complete image in the live mapping.
            let displayed = unsafe {
                std::slice::from_raw_parts(surface.mapping.view.as_ptr().add(offset), image.len())
            };
            assert_eq!(displayed, image);
            let rows = header.rows[slot].load(Ordering::Relaxed) as usize;
            let span = (rows & 0xffff) * 64..(rows >> 16) * 64;
            viewer[span.clone()].copy_from_slice(&displayed[span]);
            assert_eq!(viewer, image);
        }
    }
}
