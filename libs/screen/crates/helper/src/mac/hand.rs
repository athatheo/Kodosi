use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::{
        OnceLock,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};

use super::{app, session::Physical};

const FIRST: Duration = Duration::from_secs(1);
const HEARD: [CGEventType; 14] = [
    CGEventType::MouseMoved,
    CGEventType::LeftMouseDown,
    CGEventType::LeftMouseUp,
    CGEventType::LeftMouseDragged,
    CGEventType::RightMouseDown,
    CGEventType::RightMouseUp,
    CGEventType::RightMouseDragged,
    CGEventType::OtherMouseDown,
    CGEventType::OtherMouseUp,
    CGEventType::OtherMouseDragged,
    CGEventType::ScrollWheel,
    CGEventType::KeyDown,
    CGEventType::KeyUp,
    CGEventType::FlagsChanged,
];

static STARTED: OnceLock<Instant> = OnceLock::new();
static LOCAL: AtomicU64 = AtomicU64::new(0);
static TARGET: AtomicU32 = AtomicU32::new(0);
static ESCAPE: AtomicU64 = AtomicU64::new(0);

pub(super) fn watch(pid: Option<u32>) {
    let pid = pid.unwrap_or(0);
    if TARGET.swap(pid, Ordering::AcqRel) != pid {
        ESCAPE.store(0, Ordering::Relaxed);
    }
}

pub(super) fn busy() -> bool {
    let at = LOCAL.load(Ordering::Relaxed);
    at != 0 && Duration::from_millis(now().saturating_sub(at)) < FIRST
}

fn now() -> u64 {
    u64::try_from(STARTED.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(super) struct Tap {
    port: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    targeted: bool,
}

impl Tap {
    pub(super) fn new() -> Option<Self> {
        let mask = HEARD
            .iter()
            .fold(0, |mask: CGEventMask, kind| mask | 1 << kind.0);
        // A floating command bar can receive keys while the target remains
        // the front normal window. Only annotated events know the recipient.
        let targeted = TARGET.load(Ordering::Acquire) != 0;
        let location = if targeted {
            CGEventTapLocation::AnnotatedSessionEventTap
        } else {
            CGEventTapLocation::HIDEventTap
        };
        // SAFETY: the callback only reads the events that it is given, and takes no user data.
        let port = unsafe {
            CGEvent::tap_create(
                location,
                CGEventTapPlacement::TailAppendEventTap,
                CGEventTapOptions::ListenOnly,
                mask,
                Some(heard),
                ptr::null_mut(),
            )
        }?;
        let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
        // SAFETY: `kCFRunLoopCommonModes` is an immutable Core Foundation constant.
        let modes = unsafe { kCFRunLoopCommonModes };
        CFRunLoop::main()?.add_source(Some(&source), modes);
        Some(Self {
            port,
            source,
            targeted,
        })
    }

    pub(super) fn matches_target(&self) -> bool {
        self.targeted == (TARGET.load(Ordering::Acquire) != 0)
    }

    pub(super) fn resume(&self) {
        CGEvent::tap_enable(&self.port, true);
    }

    pub(super) fn enabled(&self) -> bool {
        CGEvent::tap_is_enabled(&self.port)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.source.invalidate();
        self.port.invalidate();
    }
}

pub(super) const MARK: i64 = 0x4b6f_646f_7369;

unsafe extern "C-unwind" fn heard(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _user: *mut c_void,
) -> *mut CGEvent {
    match kind {
        CGEventType::TapDisabledByTimeout => {
            app::resume_after_timeout();
            return event.as_ptr();
        }
        CGEventType::TapDisabledByUserInput => return event.as_ptr(),
        _ => {}
    }
    // SAFETY: the event is valid during the call.
    let event_ref = unsafe { event.as_ref() };
    if CGEvent::integer_value_field(Some(event_ref), CGEventField::EventSourceUserData) != MARK {
        let field = |key| CGEvent::integer_value_field(Some(event_ref), key);
        let pid = TARGET.load(Ordering::Acquire);
        // While an agent works in a window, its own clicks come from a program too.
        let by_hand = field(CGEventField::EventSourceUnixProcessID) == 0;
        if pid == 0 || by_hand {
            LOCAL.store(now().max(1), Ordering::Relaxed);
        }
        if pid != 0 && by_hand {
            let recipient = field(CGEventField::EventTargetUnixProcessID);
            let direct = recipient <= 0 || recipient == i64::from(pid);
            match kind {
                CGEventType::KeyDown if field(CGEventField::KeyboardEventAutorepeat) == 0 => {
                    let escape = field(CGEventField::KeyboardEventKeycode) == 53;
                    let at = if escape { now().max(1) } else { 0 };
                    let previous = ESCAPE.swap(at, Ordering::Relaxed);
                    if escape && previous != 0 && at.saturating_sub(previous) <= 500 {
                        ESCAPE.store(0, Ordering::Relaxed);
                        app::physical(Physical::Stop);
                    } else if direct {
                        app::physical(Physical::Key);
                    }
                }
                CGEventType::ScrollWheel
                    if field(CGEventField::ScrollWheelEventMomentumPhase) != 0 => {}
                CGEventType::LeftMouseDown
                | CGEventType::RightMouseDown
                | CGEventType::OtherMouseDown
                | CGEventType::ScrollWheel => {
                    ESCAPE.store(0, Ordering::Relaxed);
                    if direct {
                        app::physical(Physical::Pointer(CGEvent::location(Some(event_ref))));
                    }
                }
                _ => {}
            }
        }
    }
    event.as_ptr()
}
