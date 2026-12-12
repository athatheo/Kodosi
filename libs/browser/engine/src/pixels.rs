//! Local offscreen presentation. The host tells only a local viewer which
//! engine process owns the mapping. Remote viewers continue to use the encoder.
use std::{
    io,
    ptr::NonNull,
    sync::atomic::{AtomicU32, Ordering},
};

use shared_browser::link::FromEngine;
use stream::Size;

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

    pub(crate) fn draw_pixels(&mut self, pixels: &[u8], width: usize, height: usize, _size: Size) {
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
        if let Some(surface) = self.surface.as_mut() {
            surface.paint(pixels);
            if changed {
                self.link.send(&FromEngine::Layer {
                    window: self.window,
                    context: surface.mapping.context(),
                    revision: surface.revision,
                });
            }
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
}

const _: () = assert!(size_of::<Header>() == 16);

// File descriptors and handles can be reused by a different window before
// Qt opens them. Give each allocation a distinct identity in this process.
static NEXT_REVISION: AtomicU32 = AtomicU32::new(1);

struct Surface {
    mapping: Mapping,
    revision: u32,
    size: (usize, usize),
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
                magic: u32::from_le_bytes(*b"KBG2"),
                width: width as u16,
                height: height as u16,
                revision,
                generation: AtomicU32::new(0),
            })
        };
        Ok(Self {
            mapping,
            revision,
            size: (width, height),
        })
    }

    fn paint(&mut self, pixels: &[u8]) {
        let bytes = self.size.0 * self.size.1 * 4;
        assert_eq!(pixels.len(), bytes);
        // SAFETY: the header remains initialized and mapped for the lifetime of self.
        let header = unsafe { self.mapping.view.cast::<Header>().as_ref() };
        let generation = header.generation.load(Ordering::Relaxed).wrapping_add(1);
        let start = size_of::<Header>() + (generation as usize & 1) * bytes;
        // SAFETY: CEF's separate buffer lives for this call. The inactive slot is
        // exactly one picture long and the engine UI thread is its only writer.
        unsafe {
            self.mapping
                .view
                .as_ptr()
                .add(start)
                .copy_from_nonoverlapping(pixels.as_ptr(), bytes)
        };
        header.generation.store(generation, Ordering::Release);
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
