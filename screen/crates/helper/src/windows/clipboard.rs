use std::{thread, time::Duration};

use screen::link::MOST_CLIPBOARD;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
                IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
                SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
    },
    core::{PCWSTR, w},
};

use super::app::Window;

const TRIES: u32 = 10;
const RETRY: Duration = Duration::from_millis(10);
const PRIVATE: [PCWSTR; 2] = [
    w!("ExcludeClipboardContentFromMonitorProcessing"),
    w!("Clipboard Viewer Ignore"),
];
const ALLOWED: [PCWSTR; 2] = [
    w!("CanIncludeInClipboardHistory"),
    w!("CanUploadToCloudClipboard"),
];

pub(super) struct Clipboard {
    seen: u32,
    last: Option<String>,
}

impl Clipboard {
    pub(super) fn new() -> Self {
        Self {
            seen: sequence(),
            last: None,
        }
    }

    pub(super) fn is_new(&mut self, text: &str) -> bool {
        if self.last.as_deref() == Some(text) {
            return false;
        }
        self.last = Some(text.to_owned());
        true
    }

    pub(super) fn settle(&mut self) {
        self.seen = sequence();
    }

    pub(super) fn changed(&mut self) -> bool {
        let now = sequence();
        now != std::mem::replace(&mut self.seen, now)
    }

    pub(super) fn put(&mut self, window: Window, text: &str) {
        self.last = Some(text.to_owned());
        window.put_clipboard(text);
        self.seen = sequence();
    }
}

fn sequence() -> u32 {
    // SAFETY: a getter.
    unsafe { GetClipboardSequenceNumber() }
}

pub(super) fn write(owner: HWND, text: &str) {
    if !open(Some(owner)) {
        return;
    }
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the clipboard is open, the memory holds the text, and the clipboard owns the memory.
    unsafe {
        if EmptyClipboard().is_ok()
            && let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice()))
        {
            let locked = GlobalLock(memory).cast::<u16>();
            let set = !locked.is_null() && {
                locked.copy_from_nonoverlapping(units.as_ptr(), units.len());
                drop(GlobalUnlock(memory));
                SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))).is_ok()
            };
            if !set {
                drop(GlobalFree(Some(memory)));
            }
        }
        drop(CloseClipboard());
    }
}

/// Reading may wait for the program that copied it, so this runs away from the link's thread.
pub(super) fn copied() -> Option<String> {
    if !open(None) {
        return None;
    }
    let text = if private() { None } else { text() };
    // SAFETY: the clipboard was opened above.
    drop(unsafe { CloseClipboard() });
    text
}

fn text() -> Option<String> {
    // SAFETY: the clipboard is open, and its data stays while it is.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?.0);
        let units = GlobalSize(memory) / 2;
        if units == 0 || units > MOST_CLIPBOARD + 1 {
            return None;
        }
        let locked = GlobalLock(memory).cast::<u16>();
        if locked.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(locked, units);
        let end = all.iter().position(|unit| *unit == 0).unwrap_or(units);
        let text = String::from_utf16(&all[..end]).ok();
        drop(GlobalUnlock(memory));
        text.filter(|text| !text.is_empty() && text.len() <= MOST_CLIPBOARD)
    }
}

fn private() -> bool {
    PRIVATE.into_iter().any(|name| held(name).is_some())
        || ALLOWED
            .into_iter()
            .any(|name| held(name).is_some_and(says_no))
}

fn held(name: PCWSTR) -> Option<u32> {
    // SAFETY: registering a format by its name returns the same number each time.
    unsafe {
        let format = RegisterClipboardFormatW(name);
        (format != 0 && IsClipboardFormatAvailable(format).is_ok()).then_some(format)
    }
}

fn says_no(format: u32) -> bool {
    // SAFETY: the clipboard is open, so its data stays while it is read.
    unsafe {
        let Ok(data) = GetClipboardData(format) else {
            return false;
        };
        let memory = HGLOBAL(data.0);
        if GlobalSize(memory) < size_of::<u32>() {
            return false;
        }
        let locked = GlobalLock(memory).cast::<u32>();
        if locked.is_null() {
            return false;
        }
        let no = locked.read_unaligned() == 0;
        drop(GlobalUnlock(memory));
        no
    }
}

fn open(owner: Option<HWND>) -> bool {
    for _ in 0..TRIES {
        // SAFETY: the clipboard is closed again by the caller.
        if unsafe { OpenClipboard(owner) }.is_ok() {
            return true;
        }
        thread::sleep(RETRY);
    }
    false
}
