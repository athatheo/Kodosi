use std::{
    ptr::{self, NonNull},
    time::{Duration, Instant},
};

use objc2_app_kit::NSWorkspace;
use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize, ConcreteType,
};

use super::{hand, item, power, sources};

const NEAR: f64 = 1.0;
const LIMIT: Duration = Duration::from_millis(500);
const AX_TIMEOUT: f32 = 0.2;

async fn bounded(work: impl FnOnce(Instant) -> bool + Send + 'static) -> bool {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let Ok(permit) = SLOT.try_acquire() else {
        return false;
    };
    let deadline = Instant::now() + LIMIT;
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        objc2::rc::autoreleasepool(|_| work(deadline))
    });
    matches!(tokio::time::timeout(LIMIT, task).await, Ok(Ok(true)))
}

pub(super) async fn focused(target: sources::Placed) -> bool {
    bounded(move |_| {
        // SAFETY: the system element is retained, and the timeout is positive.
        let system = unsafe { AXUIElement::new_system_wide() };
        // SAFETY: the system-wide element sets the timeout for this helper's AX calls.
        if unsafe { system.set_messaging_timeout(AX_TIMEOUT) } != AXError::Success {
            return false;
        }
        let Some(app) = attribute::<AXUIElement>(&system, "AXFocusedApplication") else {
            return false;
        };
        let mut pid = 0;
        // SAFETY: `pid` is valid for the duration of the call.
        if unsafe { app.pid(NonNull::from(&mut pid)) } != AXError::Success || pid != target.owner {
            return false;
        }
        let Some(window) = attribute::<AXUIElement>(&app, "AXFocusedWindow") else {
            return false;
        };
        attribute::<CFString>(&window, "AXRole").is_some_and(|role| role.to_string() == "AXWindow")
            && frame(&window).is_some_and(|bounds| near(bounds, target.bounds))
            && NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .is_some_and(|front| front.processIdentifier() == target.owner)
            && sources::focused(target.id)
    })
    .await
}

pub(super) async fn activate(window: u32) -> bool {
    bounded(move |deadline| bring_forward(window, deadline)).await
}

fn bring_forward(window: u32, deadline: Instant) -> bool {
    let Some(placed) = sources::placed_window(window) else {
        return false;
    };
    // SAFETY: `new_application` accepts any process ID and returns a new element.
    let app = unsafe { AXUIElement::new_application(placed.owner) };
    // SAFETY: the element is valid and the timeout is positive.
    if unsafe { app.set_messaging_timeout(AX_TIMEOUT) } != AXError::Success {
        return false;
    }
    let Some(windows) = attribute::<CFArray>(&app, "AXWindows") else {
        return false;
    };
    let mut matches = (0..windows.count())
        .take_while(|_| Instant::now() < deadline)
        .filter_map(|index| {
            let each = item::<AXUIElement>(&windows, index)?;
            frame(each)
                .is_some_and(|frame| near(frame, placed.bounds))
                .then_some(each)
        });
    let Some(found) = matches.next() else {
        return false;
    };
    let current = || Instant::now() < deadline && !hand::busy() && power::session_away().is_none();
    if matches.next().is_some() || !current() {
        return false;
    }
    let front: &CFType = CFBoolean::new(true);
    // SAFETY: windows support `AXRaise`, and apps take a `CFBoolean` for `AXFrontmost`.
    unsafe {
        found.perform_action(&CFString::from_static_str("AXRaise")) == AXError::Success
            && current()
            && app.set_attribute_value(&CFString::from_static_str("AXFrontmost"), front)
                == AXError::Success
    }
}

fn attribute<T: ConcreteType>(element: &AXUIElement, name: &'static str) -> Option<CFRetained<T>> {
    let mut value: *const CFType = ptr::null();
    // SAFETY: `value` is valid to write, and the copied value is returned retained.
    let value = unsafe {
        let error = element
            .copy_attribute_value(&CFString::from_static_str(name), NonNull::from(&mut value));
        if error != AXError::Success {
            return None;
        }
        CFRetained::from_raw(NonNull::new(value.cast_mut())?)
    };
    value.downcast::<T>().ok()
}

fn frame(window: &AXUIElement) -> Option<CGRect> {
    let (position, size) = (
        attribute::<AXValue>(window, "AXPosition")?,
        attribute::<AXValue>(window, "AXSize")?,
    );
    let (mut origin, mut extent) = (CGPoint::ZERO, CGSize::ZERO);
    // SAFETY: each pointer is valid to write a value of the type that it names.
    let read = unsafe {
        position.value(AXValueType::CGPoint, NonNull::from(&mut origin).cast())
            && size.value(AXValueType::CGSize, NonNull::from(&mut extent).cast())
    };
    read.then_some(CGRect::new(origin, extent))
}

fn near(one: CGRect, other: CGRect) -> bool {
    (one.origin.x - other.origin.x).abs() <= NEAR
        && (one.origin.y - other.origin.y).abs() <= NEAR
        && (one.size.width - other.size.width).abs() <= NEAR
        && (one.size.height - other.size.height).abs() <= NEAR
}
