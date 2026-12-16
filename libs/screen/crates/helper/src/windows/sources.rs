use screen::link::{Display, Sources, Window, WindowId};
use stream::viewer::Input;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::{
        Dxgi::{CreateDXGIFactory1, DXGI_OUTPUT_DESC, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput},
        Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
    },
    UI::{
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{
            EnumWindows, GA_ROOT, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetForegroundWindow,
            GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST,
            HWND_TOPMOST, IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY, SWP_ASYNCWINDOWPOS,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos,
            WS_EX_TOPMOST, WindowFromPoint,
        },
    },
};
use windows::core::BOOL;

const POINT_DPI: f64 = 96.0;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Screen {
    pub(super) id: u32,
    pub(super) device: String,
    pub(super) bounds: RECT,
    pub(super) scale: f64,
    primary: bool,
}

impl Screen {
    pub(super) fn pixel(&self, x: f64, y: f64) -> (f64, f64) {
        let bounds = self.bounds;
        let place = |start: i32, end: i32, at: f64| {
            at.mul_add(self.scale, f64::from(start))
                .clamp(f64::from(start), f64::from(end - 1))
        };
        (
            place(bounds.left, bounds.right, x),
            place(bounds.top, bounds.bottom, y),
        )
    }
}

pub(super) fn screens() -> Vec<Screen> {
    let mut screens: Vec<Screen> = outputs()
        .iter()
        .filter_map(|(_, output)| screen(output))
        .collect();
    screens.sort_by_key(|screen| !screen.primary);
    screens
}

pub(super) fn sources(screens: &[Screen], previous: &[Window], next: &mut u32) -> Sources {
    Sources {
        displays: screens
            .iter()
            .map(|screen| Display {
                id: screen.id,
                width: f64::from(screen.bounds.right - screen.bounds.left) / screen.scale,
                height: f64::from(screen.bounds.bottom - screen.bounds.top) / screen.scale,
                scale: screen.scale,
            })
            .collect(),
        windows: windows(previous, next),
    }
}

fn windows(previous: &[Window], next: &mut u32) -> Vec<Window> {
    unsafe extern "system" fn collect(handle: HWND, context: LPARAM) -> BOOL {
        // SAFETY: EnumWindows calls synchronously on this thread with our Vec pointer.
        let output = unsafe { &mut *(context.0 as *mut Vec<Window>) };
        if let Some(window) = describe_window(handle) {
            output.push(window);
        }
        BOOL::from(output.len() < 512)
    }
    let mut found: Vec<Window> = Vec::new();
    // SAFETY: found lives until all callbacks have returned.
    drop(unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) });
    for window in &mut found {
        window.id = previous
            .iter()
            .find(|old| old.native == window.native && old.pid == window.pid)
            .map_or_else(
                || {
                    *next = next.saturating_add(1);
                    *next
                },
                |old| old.id,
            );
    }
    found.sort_unstable_by_key(|w| w.id);
    found
}

pub(super) fn handle(target: WindowId) -> Option<HWND> {
    let handle = HWND(usize::try_from(target.native).ok()? as *mut _);
    let mut pid = 0;
    // SAFETY: the OS validates the handle and writes only to pid.
    unsafe { GetWindowThreadProcessId(handle, Some(&raw mut pid)) };
    (pid != 0 && pid == target.pid).then_some(handle)
}

fn bounds(handle: HWND) -> Option<RECT> {
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    let mut rect = RECT::default();
    let mut cloaked = 0u32;
    // SAFETY: these queries cannot retain the local output buffers.
    unsafe {
        if !IsWindowVisible(handle).as_bool() || IsIconic(handle).as_bool() {
            return None;
        }
        DwmGetWindowAttribute(handle, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).ok()?;
        if cloaked != 0 {
            return None;
        }
        DwmGetWindowAttribute(
            handle,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            u32::try_from(size_of::<RECT>()).ok()?,
        )
        .ok()?;
    }
    (rect.right - rect.left >= 64 && rect.bottom - rect.top >= 64).then_some(rect)
}

fn describe_window(handle: HWND) -> Option<Window> {
    let rect = bounds(handle)?;
    let mut title = [0u16; 512];
    let mut class = [0u16; 128];
    let mut pid = 0;
    // SAFETY: the destination slices live throughout each call.
    let (n, m, dpi) = unsafe {
        GetWindowThreadProcessId(handle, Some(&raw mut pid));
        (
            GetWindowTextW(handle, &mut title),
            GetClassNameW(handle, &mut class),
            GetDpiForWindow(handle),
        )
    };
    if n <= 0 || m <= 0 || pid == 0 || pid == std::process::id() || dpi == 0 {
        return None;
    }
    let scale = f64::from(dpi) / POINT_DPI;
    Some(Window {
        id: 0,
        native: u64::try_from(handle.0 as usize).ok()?,
        pid,
        title: String::from_utf16_lossy(&title[..usize::try_from(n).ok()?]),
        app: String::from_utf16_lossy(&class[..usize::try_from(m).ok()?]),
        x: f64::from(rect.left),
        y: f64::from(rect.top),
        width: f64::from(rect.right - rect.left) / scale,
        height: f64::from(rect.bottom - rect.top) / scale,
        scale,
    })
}

pub(super) fn active(target: WindowId) -> bool {
    // SAFETY: GetForegroundWindow returns a borrowed handle for comparison only.
    handle(target).is_some_and(|window| unsafe { GetForegroundWindow() } == window)
}

/// Puts the window on top of the others. Windows can refuse it the keyboard, because this
/// program is in the background. The press that follows then gives it the keyboard.
pub(super) fn raise(target: WindowId) -> Option<()> {
    let window = handle(target)?;
    // A program that hangs must not hold this one.
    let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: the OS validates the handle, and these calls take no pointers of ours.
    unsafe {
        if GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize == 0 {
            SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, keep).ok()?;
            SetWindowPos(window, Some(HWND_NOTOPMOST), 0, 0, 0, 0, keep).ok()?;
        }
        let _ = SetForegroundWindow(window);
    }
    Some(())
}

pub(super) fn window_input(target: WindowId, input: &Input) -> Option<Screen> {
    let window = handle(target)?;
    let rect = bounds(window)?;
    let screen = Screen {
        id: target.id,
        device: String::new(),
        bounds: rect,
        // SAFETY: GetDpiForWindow returns zero if the handle has expired.
        scale: f64::from(unsafe { GetDpiForWindow(window) }) / POINT_DPI,
        primary: false,
    };
    if screen.scale <= 0.0 {
        return None;
    }
    if let Input::Mouse { x, y, .. } = input {
        let (across, down) = (x * screen.scale, y * screen.scale);
        if !(0.0..f64::from(rect.right - rect.left)).contains(&across)
            || !(0.0..f64::from(rect.bottom - rect.top)).contains(&down)
        {
            return None;
        }
        let at = POINT {
            x: rect.left + across as i32,
            y: rect.top + down as i32,
        };
        // SAFETY: a hit test returns a borrowed handle, compared before dispatch.
        if unsafe { GetAncestor(WindowFromPoint(at), GA_ROOT) } != window {
            return None;
        }
    } else if !active(target) {
        return None;
    }
    Some(screen)
}

pub(super) fn outputs() -> Vec<(IDXGIAdapter1, IDXGIOutput)> {
    // SAFETY: `CreateDXGIFactory1` takes no pointers and returns a new factory.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    // SAFETY: `EnumAdapters1` accepts any index and fails past the last adapter.
    for adapter in (0..).map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok()) {
        // SAFETY: `EnumOutputs` accepts any index and fails past the last output.
        for output in (0..).map_while(|index| unsafe { adapter.EnumOutputs(index) }.ok()) {
            if describe(&output).is_some_and(|described| described.AttachedToDesktop.as_bool()) {
                found.push((adapter.clone(), output));
            }
        }
    }
    found
}

pub(super) fn describe(output: &IDXGIOutput) -> Option<DXGI_OUTPUT_DESC> {
    // SAFETY: `GetDesc` only reads the valid `output`.
    unsafe { output.GetDesc() }.ok()
}

pub(super) fn device(described: &DXGI_OUTPUT_DESC) -> String {
    let name = &described.DeviceName;
    let end = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

pub(super) fn scale(monitor: HMONITOR) -> f64 {
    let (mut across, mut down) = (0, 0);
    // SAFETY: both pointers are valid to write.
    match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut across, &raw mut down) } {
        Ok(()) if across > 0 => f64::from(across) / POINT_DPI,
        _ => 1.0,
    }
}

fn screen(output: &IDXGIOutput) -> Option<Screen> {
    let described = describe(output)?;
    let device = device(&described);
    let mut monitor = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: `monitor` is valid to write, and its `cbSize` is set.
    let primary = unsafe { GetMonitorInfoW(described.Monitor, &raw mut monitor) }.as_bool()
        && monitor.dwFlags & MONITORINFOF_PRIMARY != 0;
    Some(Screen {
        id: number(&device)?,
        device,
        bounds: described.DesktopCoordinates,
        scale: scale(described.Monitor),
        primary,
    })
}

fn number(device: &str) -> Option<u32> {
    let digits = device.len() - device.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    device[device.len() - digits..].parse().ok()
}
