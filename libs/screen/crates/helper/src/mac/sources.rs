use block2::RcBlock;
use objc2::rc::Retained;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CGPoint, CGRect};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID,
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowBounds, kCGWindowLayer,
    kCGWindowNumber, kCGWindowOwnerPID,
};
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{SCDisplay, SCShareableContent, SCWindow};
use screen::link::{Display, Source, Sources, Window};

use super::{item, rect, value};

const SMALLEST_WINDOW: f64 = 64.0;
const APP_LAYER: isize = 0;

pub(super) struct Content(Retained<SCShareableContent>);

// SAFETY: shareable content is an immutable snapshot once `ScreenCaptureKit` creates it.
unsafe impl Send for Content {}

impl Content {
    pub(super) fn request(done: impl Fn(Option<Self>) + Send + Sync + 'static) {
        let block = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
            // SAFETY: the immutable snapshot is null or valid for this callback.
            done(unsafe { Retained::retain(content) }.map(Self));
        });
        // SAFETY: the completion block takes the framework's nullable content and error.
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
                true, true, &block,
            );
        }
    }

    pub(super) fn sources(&self) -> Sources {
        let main = CGMainDisplayID();
        // SAFETY: this getter only reads the valid content snapshot.
        let mut displays: Vec<(Display, CGRect)> = unsafe { self.0.displays() }
            .iter()
            .map(|display| {
                // SAFETY: these getters only read the valid content snapshot.
                let (id, frame) = unsafe { (display.displayID(), display.frame()) };
                let display = Display {
                    id,
                    width: frame.size.width,
                    height: frame.size.height,
                    scale: scale(id),
                };
                (display, frame)
            })
            .collect();
        displays.sort_by_key(|(display, _)| display.id != main);
        // SAFETY: this getter only reads the valid content snapshot.
        let windows = unsafe { self.0.windows() }
            .iter()
            .filter_map(|window| listed(&window, &displays))
            .collect();
        Sources {
            displays: displays.into_iter().map(|(display, _)| display).collect(),
            windows,
        }
    }

    pub(super) fn display(&self, id: u32) -> Option<Retained<SCDisplay>> {
        // SAFETY: these getters only read the valid content snapshot.
        unsafe { self.0.displays() }
            .iter()
            .find(|display| unsafe { display.displayID() } == id)
    }

    pub(super) fn window(&self, id: u32) -> Option<Retained<SCWindow>> {
        // SAFETY: these getters only read the valid content snapshot.
        unsafe { self.0.windows() }
            .iter()
            .find(|window| unsafe { window.windowID() } == id)
    }
}

fn listed(window: &SCWindow, displays: &[(Display, CGRect)]) -> Option<Window> {
    // SAFETY: these getters only read the valid content snapshot.
    let (layer, shown, frame) =
        unsafe { (window.windowLayer(), window.isOnScreen(), window.frame()) };
    if layer != APP_LAYER
        || !shown
        || frame.size.width < SMALLEST_WINDOW
        || frame.size.height < SMALLEST_WINDOW
    {
        return None;
    }
    // SAFETY: these getters only read the valid content snapshot.
    let (id, app, title) = unsafe {
        (
            window.windowID(),
            window.owningApplication()?,
            window.title(),
        )
    };
    let middle = CGPoint {
        x: frame.origin.x + frame.size.width / 2.0,
        y: frame.origin.y + frame.size.height / 2.0,
    };
    let scale = displays
        .iter()
        .find(|(_, display)| contains(*display, middle))
        .or_else(|| displays.first())
        .map_or(1.0, |(display, _)| display.scale);
    Some(Window {
        id,
        native: u64::from(id),
        // SAFETY: the owning app belongs to this content snapshot.
        pid: u32::try_from(unsafe { app.processID() }).ok()?,
        x: frame.origin.x,
        y: frame.origin.y,
        // SAFETY: this getter only reads the valid content snapshot.
        app: unsafe { app.applicationName() }.to_string(),
        title: title.map_or_else(String::new, |title| title.to_string()),
        width: frame.size.width,
        height: frame.size.height,
        scale,
    })
}

fn scale(display: u32) -> f64 {
    let mode = CGDisplayCopyDisplayMode(display);
    let (pixels, points) = (
        CGDisplayMode::pixel_width(mode.as_deref()),
        CGDisplayMode::width(mode.as_deref()),
    );
    if points == 0 {
        1.0
    } else {
        number(pixels) / number(points)
    }
}

fn number(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

pub(super) fn contains(rect: CGRect, point: CGPoint) -> bool {
    point.x >= rect.origin.x
        && point.y >= rect.origin.y
        && point.x < rect.origin.x + rect.size.width
        && point.y < rect.origin.y + rect.size.height
}

pub(super) fn bounds(source: Source) -> Option<CGRect> {
    match source {
        Source::Display { id } => Some(CGDisplayBounds(id)),
        Source::Window { id } => placed_window(id).map(|window| window.bounds),
    }
}

pub(super) struct Placed {
    pub(super) id: u32,
    pub(super) owner: i32,
    pub(super) bounds: CGRect,
    layer: i64,
}

pub(super) fn placed_window(id: u32) -> Option<Placed> {
    let windows = CGWindowListCopyWindowInfo(CGWindowListOption::OptionIncludingWindow, id)?;
    placed(&windows).find(|window| window.id == id)
}

pub(super) fn front_window_at(at: CGPoint) -> Option<u32> {
    let windows = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    )?;
    placed(&windows)
        .find(|window| window.layer == 0 && contains(window.bounds, at))
        .map(|window| window.id)
}

pub(super) fn front_window() -> Option<u32> {
    let windows = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    )?;
    placed(&windows)
        .find(|window| window.layer == 0)
        .map(|w| w.id)
}

pub(super) fn uncovered(id: u32, at: CGPoint) -> bool {
    let Some(windows) = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    ) else {
        return false;
    };
    placed(&windows)
        .find(|window| window.layer >= 0 && contains(window.bounds, at))
        .is_some_and(|window| window.id == id)
}

pub(super) fn focused(id: u32) -> bool {
    let Some(windows) = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    ) else {
        return false;
    };
    let Some(front) = placed(&windows).find(|window| window.layer == 0) else {
        return false;
    };
    // Menus and sheets may belong to the same application, but not to this grant.
    front.id == id
        && !placed(&windows)
            .take_while(|window| window.id != id)
            .any(|window| window.owner == front.owner && window.layer > 0)
}

fn placed(windows: &CFArray) -> impl Iterator<Item = Placed> {
    (0..windows.count()).filter_map(move |index| {
        let window = item::<CFDictionary>(windows, index)?;
        // SAFETY: the `kCGWindow` keys are immutable Core Graphics constants.
        let (id, owner, layer, bounds) = unsafe {
            (
                kCGWindowNumber,
                kCGWindowOwnerPID,
                kCGWindowLayer,
                kCGWindowBounds,
            )
        };
        let number = |key: &CFString| value::<CFNumber>(window, key)?.as_i64();
        Some(Placed {
            id: u32::try_from(number(id)?).ok()?,
            owner: i32::try_from(number(owner)?).ok()?,
            bounds: value::<CFDictionary>(window, bounds).and_then(rect)?,
            layer: number(layer)?,
        })
    })
}
