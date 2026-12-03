use screen::link::{Display, Sources};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Dxgi::{CreateDXGIFactory1, DXGI_OUTPUT_DESC, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput},
        Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::MONITORINFOF_PRIMARY,
    },
};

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

pub(super) fn sources(screens: &[Screen]) -> Sources {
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
        windows: Vec::new(),
    }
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
