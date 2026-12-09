#![allow(unsafe_code)]

/// Seconds that local time is ahead of UTC at `unix_secs`.
#[cfg(unix)]
pub fn utc_offset_at(unix_secs: i64) -> Option<i32> {
    use nix::libc;

    let secs = libc::time_t::try_from(unix_secs).ok()?;
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r writes only `local`. It reads TZ, which Kodosi never mutates at runtime.
    if unsafe { libc::localtime_r(&raw const secs, local.as_mut_ptr()) }.is_null() {
        return None;
    }
    // SAFETY: localtime_r filled `local`.
    i32::try_from(unsafe { local.assume_init() }.tm_gmtoff).ok()
}

/// Seconds that local time is ahead of UTC on Windows.
#[cfg(windows)]
pub fn utc_offset_at(_unix_secs: i64) -> Option<i32> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};

    // Convert a civil Y-M-D h:m:s to seconds since 1970-01-01 (Howard Hinnant's algorithm).
    let civil_secs = |st: SYSTEMTIME| -> i64 {
        let mut y = i64::from(st.wYear);
        let m = i64::from(st.wMonth);
        let d = i64::from(st.wDay);
        if m <= 2 {
            y -= 1;
        }
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        days * 86_400
            + i64::from(st.wHour) * 3_600
            + i64::from(st.wMinute) * 60
            + i64::from(st.wSecond)
    };

    // SAFETY: zeroed SYSTEMTIME is valid and each call writes only its out-parameter.
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        GetSystemTime(&raw mut utc);
        GetLocalTime(&raw mut local);
    }
    let diff = civil_secs(local) - civil_secs(utc);
    let minutes = (diff + if diff >= 0 { 30 } else { -30 }) / 60;
    i32::try_from(minutes * 60).ok()
}
