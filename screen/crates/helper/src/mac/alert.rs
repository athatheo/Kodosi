use std::{cell::Cell, ptr, ptr::NonNull};

use block2::RcBlock;
use dispatch2::MainThreadBound;
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, define_class, msg_send, rc::Retained,
    runtime::NSObject, sel,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSApplication, NSEvent,
    NSEventMask,
};
use objc2_foundation::{
    NSObjectNSThreadPerformAdditions as _, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer,
};
use objc2_security::{SecCSFlags, SecCode, errSecSuccess, kSecCSStrictValidate};
use screen::link::Question;
use tokio::sync::mpsc;

use super::session::Event;

/// "Allow" stays disabled this long so a click or key meant for another app cannot press it.
const WAKING: f64 = 1.0;
const ESCAPE: u16 = 53;

thread_local! {
    static SHOWING: Cell<Showing> = const { Cell::new(Showing::No) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Showing {
    No,
    Yes,
    Quitting,
}

pub(super) fn intact() -> Result<(), String> {
    let mut code = ptr::null_mut();
    // SAFETY: `code` is valid to write.
    let found = unsafe { SecCode::copy_self(SecCSFlags::DefaultFlags, NonNull::from(&mut code)) };
    let code = NonNull::new(code)
        .filter(|_| found == errSecSuccess)
        // SAFETY: the call succeeded, so `code` holds a retained code object.
        .map(|code| unsafe { objc2_core_foundation::CFRetained::from_raw(code) })
        .ok_or("Kodosi Screen cannot read its own signature")?;
    let mut on_disk = ptr::null();
    // SAFETY: `on_disk` is valid to write.
    let read =
        unsafe { code.copy_static_code(SecCSFlags::DefaultFlags, NonNull::from(&mut on_disk)) };
    let on_disk = NonNull::new(on_disk.cast_mut())
        .filter(|_| read == errSecSuccess)
        // SAFETY: the call succeeded, so `on_disk` holds a retained code object.
        .map(|on_disk| unsafe { objc2_core_foundation::CFRetained::from_raw(on_disk) })
        .ok_or("Kodosi Screen cannot find its bundle")?;
    // SAFETY: `on_disk` is a valid code object.
    let valid = unsafe { on_disk.check_validity(SecCSFlags(kSecCSStrictValidate), None) };
    (valid == errSecSuccess).ok_or_else(|| {
        format!("Kodosi Screen's bundle is not as its team signed it ({valid}), so it asks nothing")
    })
}

pub(super) fn show(question: Question, alert: u64, events: mpsc::UnboundedSender<Event>) {
    let asking = Asking::new(Ask {
        question,
        alert,
        events,
    });
    // SAFETY: `Asking` implements `show`, which takes no argument.
    unsafe {
        asking.performSelectorOnMainThread_withObject_waitUntilDone(sel!(show), None, false);
    }
}

pub(super) fn quit_after() -> bool {
    let showing = SHOWING.get() != Showing::No;
    if showing && let Some(main) = MainThreadMarker::new() {
        SHOWING.set(Showing::Quitting);
        NSApplication::sharedApplication(main).abortModal();
    }
    showing
}

struct Ask {
    question: Question,
    alert: u64,
    events: mpsc::UnboundedSender<Event>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "KodosiScreenAsking"]
    #[ivars = Ask]
    struct Asking;

    impl Asking {
        #[unsafe(method(show))]
        fn show(&self) {
            let Some(main) = MainThreadMarker::new() else {
                return;
            };
            let ask = self.ivars();
            let allowed = ask_in(main, &ask.question);
            drop(ask.events.send(Event::Answered {
                alert: ask.alert,
                answer: Ok(allowed),
            }));
            if SHOWING.replace(Showing::No) == Showing::Quitting {
                NSApplication::sharedApplication(main).terminate(None);
            }
        }
    }
);

impl Asking {
    fn new(ask: Ask) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ask);
        // SAFETY: `this` is freshly allocated, and `NSObject`'s `init` takes no arguments.
        unsafe { msg_send![super(this), init] }
    }
}

fn ask_in(main: MainThreadMarker, question: &Question) -> bool {
    let app = NSApplication::sharedApplication(main);
    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(&question.message));
    alert.setInformativeText(&NSString::from_str(&question.detail));
    alert.addButtonWithTitle(&NSString::from_str(&question.refuse));
    let allow = alert.addButtonWithTitle(&NSString::from_str(&question.allow));
    allow.setEnabled(false);
    let allow = MainThreadBound::new(allow, main);
    let waking = RcBlock::new(move |_: NonNull<NSTimer>| {
        if let Some(main) = MainThreadMarker::new() {
            allow.get(main).setEnabled(true);
        }
    });
    // SAFETY: the timer goes on the main run loop only, so its block runs on the main thread.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(WAKING, false, &waking) };
    // SAFETY: this runs on the main thread, and `NSRunLoopCommonModes` is a valid mode.
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    let escape = RcBlock::new(|event: NonNull<NSEvent>| {
        // SAFETY: AppKit hands the monitor a valid event.
        if unsafe { event.as_ref() }.keyCode() == ESCAPE
            && let Some(main) = MainThreadMarker::new()
        {
            NSApplication::sharedApplication(main).stopModalWithCode(NSAlertFirstButtonReturn);
            return ptr::null_mut();
        }
        event.as_ptr()
    });
    // SAFETY: `escape` matches the handler type and outlives the monitor, which is removed below.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &escape)
    };
    app.activate();
    SHOWING.set(Showing::Yes);
    let answer = alert.runModal();
    timer.invalidate();
    if let Some(monitor) = monitor {
        // SAFETY: `monitor` was added above and is removed only here.
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
    answer == NSAlertSecondButtonReturn
}
