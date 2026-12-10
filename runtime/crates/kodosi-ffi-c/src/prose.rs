use std::panic::AssertUnwindSafe;

use crate::instance::payload;
use crate::{KODOSI_FFI_DESER_FAILED, KODOSI_FFI_PANIC};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_prose(
    text: *const u8,
    text_length: usize,
    folder: *const u8,
    folder_length: usize,
    shown: *const u8,
    shown_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    let words = Words {
        text,
        text_length,
        folder,
        folder_length,
        shown,
        shown_length,
    };
    unsafe {
        read(&words, out, capacity, |text, folder, shown| {
            serde_json::to_vec(&kodosi_runtime::prose::blocks(text, folder, shown))
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_prose_written(
    text: *const u8,
    text_length: usize,
    folder: *const u8,
    folder_length: usize,
    shown: *const u8,
    shown_length: usize,
    drawn: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    let words = Words {
        text,
        text_length,
        folder,
        folder_length,
        shown,
        shown_length,
    };
    unsafe {
        read(&words, out, capacity, |text, folder, shown| {
            serde_json::to_vec(&kodosi_runtime::prose::written(text, folder, shown, drawn))
        })
    }
}

struct Words {
    text: *const u8,
    text_length: usize,
    folder: *const u8,
    folder_length: usize,
    shown: *const u8,
    shown_length: usize,
}

unsafe fn read(
    words: &Words,
    out: *mut u8,
    capacity: usize,
    read: impl FnOnce(&str, Option<&str>, &[&str]) -> serde_json::Result<Vec<u8>>,
) -> i64 {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let text = unsafe { payload(words.text, words.text_length) }.map(std::str::from_utf8);
        let folder = unsafe { payload(words.folder, words.folder_length) }.map(std::str::from_utf8);
        let shown = unsafe { payload(words.shown, words.shown_length) }.map(std::str::from_utf8);
        let (Ok(Ok(text)), Ok(Ok(folder)), Ok(Ok(shown))) = (text, folder, shown) else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        let folder = (!folder.is_empty()).then_some(folder);
        let shown: Vec<&str> = shown.lines().filter(|path| !path.is_empty()).collect();
        let Ok(blocks) = read(text, folder, &shown) else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        if blocks.len() <= capacity && !out.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(blocks.as_ptr(), out, blocks.len()) };
        }
        i64::try_from(blocks.len()).unwrap_or(i64::MAX)
    }))
    .unwrap_or_else(|_| i64::from(KODOSI_FFI_PANIC))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_prose_inline(
    text: *const u8,
    text_length: usize,
    names: *const u8,
    names_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let text = unsafe { payload(text, text_length) }.map(std::str::from_utf8);
        let names = unsafe { payload(names, names_length) }.map(|names| {
            if names.is_empty() {
                Ok(Vec::new())
            } else {
                serde_json::from_slice::<Vec<String>>(names)
            }
        });
        let (Ok(Ok(text)), Ok(Ok(names))) = (text, names) else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let Ok(runs) = serde_json::to_vec(&kodosi_runtime::prose::inline(text, &names)) else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        if runs.len() <= capacity && !out.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(runs.as_ptr(), out, runs.len()) };
        }
        i64::try_from(runs.len()).unwrap_or(i64::MAX)
    }))
    .unwrap_or_else(|_| i64::from(KODOSI_FFI_PANIC))
}
