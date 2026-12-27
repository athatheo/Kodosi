//! The local time.
#![allow(unsafe_code)]

/// How many seconds the local time was ahead of UTC at this moment.
#[cfg(unix)]
pub fn utc_offset_at(unix_secs: i64) -> Option<i32> {
    use nix::libc;

    let secs = libc::time_t::try_from(unix_secs).ok()?;
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r writes only `local`. Kodosi leaves TZ unchanged at runtime.
    if unsafe { libc::localtime_r(&raw const secs, local.as_mut_ptr()) }.is_null() {
        return None;
    }
    // SAFETY: localtime_r filled `local`.
    i32::try_from(unsafe { local.assume_init() }.tm_gmtoff).ok()
}

/// How many seconds the local time was ahead of UTC at this moment.
#[cfg(windows)]
pub fn utc_offset_at(unix_secs: i64) -> Option<i32> {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{
            FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        },
    };

    const PER_SECOND: u64 = 10_000_000;
    const FROM_1601_TO_1970: i64 = 11_644_473_600;

    let utc = u64::try_from(unix_secs.checked_add(FROM_1601_TO_1970)?).ok()?;
    let ticks = utc.checked_mul(PER_SECOND)?;
    let mut file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc_time, mut local_time) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: each call reads and writes only these three values.
    let converted = unsafe {
        FileTimeToSystemTime(&raw const file, &raw mut utc_time) != 0
            && SystemTimeToTzSpecificLocalTime(
                std::ptr::null(),
                &raw const utc_time,
                &raw mut local_time,
            ) != 0
            && SystemTimeToFileTime(&raw const local_time, &raw mut file) != 0
    };
    let ticks = (u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime);
    let ahead = (ticks / PER_SECOND).checked_signed_diff(utc)?;
    i32::try_from(ahead).ok().filter(|_| converted)
}
