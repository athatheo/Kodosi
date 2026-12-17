use std::sync::atomic::{AtomicU32, Ordering};

use screen::link::Away;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            Power::{
                PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerSetRequest,
            },
            RemoteDesktop::{
                ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTSActive, WTSFreeMemory,
                WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
            },
            StationsAndDesktops::{
                CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS,
                GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
            },
            SystemServices::POWER_REQUEST_CONTEXT_VERSION,
            Threading::{
                GetCurrentProcessId, POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT,
                REASON_CONTEXT_0,
            },
        },
        UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
        },
    },
    core::{PWSTR, w},
};

const DISPLAY_OFF: u32 = 0;
const DISPLAY_ON: u32 = 1;
const SESSION_LOCKED: i32 = 0;

static DISPLAY: AtomicU32 = AtomicU32::new(DISPLAY_ON);

pub(super) fn display_changed(state: u32) {
    DISPLAY.store(state, Ordering::Relaxed);
}

pub(super) fn display_asleep() -> bool {
    DISPLAY.load(Ordering::Relaxed) == DISPLAY_OFF
}

pub(super) fn session_away() -> Option<Away> {
    let mut session = 0;
    // SAFETY: `session` is valid to write.
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &raw mut session) }.is_err() {
        return Some(Away::Locked);
    }
    let mut buffer = PWSTR::null();
    let mut bytes = 0;
    // SAFETY: both pointers are valid to write, and Windows' buffer is freed below.
    if unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            session,
            WTSSessionInfoEx,
            &raw mut buffer,
            &raw mut bytes,
        )
    }
    .is_err()
    {
        return Some(Away::Locked);
    }
    let fits = usize::try_from(bytes).is_ok_and(|bytes| bytes >= size_of::<WTSINFOEXW>());
    // SAFETY: Windows wrote a `WTSINFOEXW` of level 1 into the buffer.
    let level = fits.then(|| unsafe {
        let level = buffer
            .0
            .cast::<WTSINFOEXW>()
            .read_unaligned()
            .Data
            .WTSInfoExLevel1;
        (level.SessionState, level.SessionFlags)
    });
    // SAFETY: `buffer` came from `WTSQuerySessionInformationW` above and is freed once.
    unsafe { WTSFreeMemory(buffer.0.cast()) };
    let Some((state, flags)) = level else {
        return Some(Away::Locked);
    };
    if state != WTSActive {
        Some(Away::AnotherAccount)
    } else if flags == SESSION_LOCKED || !shows_default_desktop() {
        Some(Away::Locked)
    } else {
        None
    }
}

fn shows_default_desktop() -> bool {
    // SAFETY: `OpenInputDesktop` takes no pointers, and the handle is closed below.
    let Ok(desktop) =
        (unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) })
    else {
        return false;
    };
    let mut name = [0_u16; 64];
    let mut needed = 0;
    // SAFETY: `name` has room for the byte count passed, and `needed` is valid to write.
    let read = unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&name)).unwrap_or_default(),
            Some(&raw mut needed),
        )
    };
    // SAFETY: `desktop` was opened above and is closed once.
    drop(unsafe { CloseDesktop(desktop) });
    let end = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    read.is_ok() && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default")
}

pub(super) fn wake() {
    let nudge = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: MOUSEEVENTF_MOVE,
                ..MOUSEINPUT::default()
            },
        },
    };
    // SAFETY: `nudge` is a fully initialized `INPUT`, and the size is `size_of::<INPUT>()`.
    unsafe {
        SendInput(
            &[nudge],
            i32::try_from(size_of::<INPUT>()).unwrap_or_default(),
        )
    };
}

#[derive(Default)]
pub(super) struct Power {
    awake: Option<HANDLE>,
}

impl Power {
    pub(super) fn keep_awake(&mut self, awake: bool) {
        if !awake {
            release(self.awake.take());
            return;
        }
        if self.awake.is_some() {
            return;
        }
        let reason = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: PWSTR(w!("Kodosi shows this screen").as_ptr().cast_mut()),
            },
        };
        // SAFETY: the reason is complete, and Windows copies its text.
        let Ok(request) = (unsafe { PowerCreateRequest(&raw const reason) }) else {
            return;
        };
        // SAFETY: `request` is the valid handle created above.
        if unsafe { PowerSetRequest(request, PowerRequestDisplayRequired) }.is_ok() {
            self.awake = Some(request);
        } else {
            // SAFETY: `request` is the valid handle created above, closed once here.
            drop(unsafe { CloseHandle(request) });
        }
    }
}

impl Drop for Power {
    fn drop(&mut self) {
        release(self.awake.take());
    }
}

fn release(request: Option<HANDLE>) {
    if let Some(request) = request {
        // SAFETY: the helper made the request and releases it once.
        unsafe {
            drop(PowerClearRequest(request, PowerRequestDisplayRequired));
            drop(CloseHandle(request));
        }
    }
}
