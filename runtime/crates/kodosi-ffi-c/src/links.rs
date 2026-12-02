use std::panic::AssertUnwindSafe;

use crate::instance::payload;
use crate::{KODOSI_FFI_DESER_FAILED, KODOSI_FFI_PANIC};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_link_decision(
    link: *const u8,
    link_length: usize,
    computer: *const u8,
    computer_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let link = unsafe { payload(link, link_length) }.map(std::str::from_utf8);
        let computer = unsafe { payload(computer, computer_length) }.map(std::str::from_utf8);
        let (Ok(Ok(link)), Ok(Ok(computer))) = (link, computer) else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        let Ok(decision) = serde_json::to_vec(&kodosi_runtime::links::decide(link, Some(computer)))
        else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        if decision.len() <= capacity && !out.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(decision.as_ptr(), out, decision.len()) };
        }
        i64::try_from(decision.len()).unwrap_or(i64::MAX)
    }))
    .unwrap_or_else(|_| i64::from(KODOSI_FFI_PANIC))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_canvas_link(
    link: *const u8,
    link_length: usize,
    home: *const u8,
    home_length: usize,
    files: *const u8,
    files_length: usize,
    tabs: *const u8,
    tabs_length: usize,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let link = unsafe { payload(link, link_length) }.map(std::str::from_utf8);
        let home = unsafe { payload(home, home_length) }.map(std::str::from_utf8);
        let files = unsafe { payload(files, files_length) }.map(std::str::from_utf8);
        let tabs = unsafe { payload(tabs, tabs_length) }.map(std::str::from_utf8);
        let (Ok(Ok(link)), Ok(Ok(home)), Ok(Ok(files)), Ok(Ok(tabs))) = (link, home, files, tabs)
        else {
            return -i64::from(KODOSI_FFI_DESER_FAILED);
        };
        let key = kodosi_runtime::links::on_canvas(
            link,
            home,
            &files.lines().collect::<Vec<_>>(),
            &tabs.lines().collect::<Vec<_>>(),
        )
        .unwrap_or_default();
        if key.len() <= capacity && !out.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(key.as_ptr(), out, key.len()) };
        }
        i64::try_from(key.len()).unwrap_or(i64::MAX)
    }))
    .unwrap_or_else(|_| i64::from(KODOSI_FFI_PANIC))
}
