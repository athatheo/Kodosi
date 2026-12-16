use std::{
    cell::{OnceCell, RefCell},
    ffi::c_void,
};

use screen::Notice;
use tokio::sync::mpsc;
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject, HGDIOBJ,
        },
        System::{
            DataExchange::AddClipboardFormatListener,
            LibraryLoader::GetModuleHandleW,
            Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification},
            SystemServices::GUID_CONSOLE_DISPLAY_STATE,
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
                DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyIcon, DestroyMenu,
                DestroyWindow, DispatchMessageW, EVENT_OBJECT_DESTROY, GetMessageW,
                GetSystemMetrics, HICON, ICONINFO, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG,
                OBJID_WINDOW, PBT_POWERSETTINGCHANGE, PostMessageW, PostQuitMessage,
                RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON, SendMessageW,
                SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx,
                TranslateMessage, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT, WM_APP,
                WM_CLIPBOARDUPDATE, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY,
                WM_DISPLAYCHANGE, WM_NULL, WM_POWERBROADCAST, WM_SETTINGCHANGE,
                WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_POPUP,
            },
        },
    },
    core::{PCWSTR, w},
};

use super::{
    clipboard, power,
    session::{self, Event},
};

const NOTICE: u32 = WM_APP + 1;
const NOTIFIED: u32 = WM_APP + 2;
const PUT_CLIPBOARD: u32 = WM_APP + 3;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const STOP: usize = 1;
const ICON: u32 = 1;
const CLASS: PCWSTR = w!("KodosiScreen");

thread_local! {
    static SHELL: OnceCell<Shell> = const { OnceCell::new() };
}

struct Shell {
    window: HWND,
    events: mpsc::UnboundedSender<Event>,
    notice: RefCell<Option<Notice>>,
    icon: RefCell<Option<Icon>>,
    taskbar_created: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    handle: usize,
    pub(super) tracking: bool,
}

impl Window {
    fn handle(self) -> HWND {
        HWND(self.handle as *mut c_void)
    }

    pub(super) fn notice(self, notice: Option<Notice>) {
        let notice = Box::into_raw(Box::new(notice));
        // SAFETY: the window procedure frees the box, and a failed post frees it here instead.
        unsafe {
            if PostMessageW(
                Some(self.handle()),
                NOTICE,
                WPARAM(0),
                LPARAM(notice as isize),
            )
            .is_err()
            {
                drop(Box::from_raw(notice));
            }
        }
    }

    pub(super) fn put_clipboard(self, text: &str) {
        // SAFETY: `SendMessageW` returns only after the window procedure has read `text`.
        unsafe {
            SendMessageW(
                self.handle(),
                PUT_CLIPBOARD,
                Some(WPARAM(0)),
                Some(LPARAM(std::ptr::from_ref(&text) as isize)),
            )
        };
    }

    fn close(self) {
        // SAFETY: `self.handle()` is the helper's window, and `WM_CLOSE` carries no pointers.
        drop(unsafe { PostMessageW(Some(self.handle()), WM_CLOSE, WPARAM(0), LPARAM(0)) });
    }
}

pub(super) fn run(token: String) {
    let (say, saying) = mpsc::channel(session::MESSAGES);
    let (events, hearing) = mpsc::unbounded_channel();
    let Some(mut window) = open(events.clone()) else {
        return;
    };
    // SAFETY: this thread pumps the messages and removes the hook before it exits.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_DESTROY,
            None,
            Some(destroyed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    window.tracking = !hook.is_invalid();
    let linked = std::thread::Builder::new()
        .name("kodosi-screen-link".to_owned())
        .spawn(move || {
            session::serve(token, window, say, saying, events, hearing);
            window.close();
        });
    if linked.is_ok() {
        let mut message = MSG::default();
        // SAFETY: `message` is valid to write.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
            // SAFETY: `GetMessageW` has just filled `message`.
            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
        if window.tracking {
            // SAFETY: the hook was installed on this thread above.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }

    unsafe extern "system" fn destroyed(
        _: HWINEVENTHOOK,
        _: u32,
        window: HWND,
        object: i32,
        child: i32,
        _: u32,
        _: u32,
    ) {
        if object == OBJID_WINDOW.0 && child == 0 && !window.is_invalid() {
            with(|shell| {
                drop(
                    shell
                        .events
                        .send(Event::Destroyed(window.0 as usize as u64)),
                )
            });
        }
    }
}

fn open(events: mpsc::UnboundedSender<Event>) -> Option<Window> {
    // SAFETY: a null module name returns the handle of the helper's own executable.
    let instance = HINSTANCE::from(unsafe { GetModuleHandleW(None) }.ok()?);
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).ok()?,
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        lpszClassName: CLASS,
        ..WNDCLASSEXW::default()
    };
    // SAFETY: the class and its procedure last as long as the helper.
    if unsafe { RegisterClassExW(&raw const class) } == 0 {
        return None;
    }
    // SAFETY: `CLASS` was registered above, and the other arguments are valid or null.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("Kodosi"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .ok()?;
    // SAFETY: `w!` yields a static null-terminated message name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let shell = Shell {
        window,
        events,
        notice: RefCell::new(None),
        icon: RefCell::new(None),
        taskbar_created,
    };
    SHELL.with(|cell| cell.set(shell)).ok()?;
    // SAFETY: `window` lives until the helper quits, which ends these registrations.
    unsafe {
        drop(WTSRegisterSessionNotification(
            window,
            NOTIFY_FOR_THIS_SESSION,
        ));
        drop(RegisterPowerSettingNotification(
            HANDLE(window.0),
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        ));
        drop(AddClipboardFormatListener(window));
    }
    Some(Window {
        handle: window.0 as usize,
        tracking: false,
    })
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        NOTICE => {
            // SAFETY: `lparam` is the box that `Window::notice` posted, freed only here.
            let notice = unsafe { Box::from_raw(lparam.0 as *mut Option<Notice>) };
            with(|shell| shell.notice(*notice));
        }
        NOTIFIED => {
            let event = u32::try_from(lparam.0 & 0xffff).unwrap_or_default();
            if event == WM_CONTEXTMENU || event == NIN_SELECT || event == NIN_KEYSELECT {
                let (x, y) = (low(wparam.0), high(wparam.0));
                with(|shell| shell.menu(x, y));
            }
        }
        WM_COMMAND if wparam.0 & 0xffff == STOP => with(Shell::stop),
        PUT_CLIPBOARD => {
            // SAFETY: `lparam` points to a `&str` that outlives this `SendMessageW` call.
            let text = unsafe { *(lparam.0 as *const &str) };
            clipboard::write(window, text);
        }
        WM_WTSSESSION_CHANGE | WM_DISPLAYCHANGE => with(Shell::changed),
        WM_POWERBROADCAST if wparam.0 == usize::try_from(PBT_POWERSETTINGCHANGE).unwrap_or(0) => {
            // SAFETY: `PBT_POWERSETTINGCHANGE` passes a `POWERBROADCAST_SETTING` in `lparam`.
            let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
            if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE
                && usize::try_from(setting.DataLength).is_ok_and(|length| length >= 4)
            {
                // SAFETY: `DataLength` is at least 4, so `Data` holds the display state's `u32`.
                let state = unsafe { setting.Data.as_ptr().cast::<u32>().read_unaligned() };
                power::display_changed(state);
                with(Shell::changed);
            }
            return LRESULT(1);
        }
        WM_CLIPBOARDUPDATE => with(Shell::clipboard_changed),
        WM_SETTINGCHANGE => with(Shell::repaint),
        WM_CLOSE => {
            // SAFETY: this thread created `window`, as `DestroyWindow` requires.
            drop(unsafe { DestroyWindow(window) });
        }
        WM_DESTROY => {
            with(|shell| shell.notice(None));
            // SAFETY: `PostQuitMessage` takes no pointers and ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
        }
        _ if SHELL.with(|cell| {
            cell.get()
                .is_some_and(|shell| shell.taskbar_created == message)
        }) =>
        {
            with(Shell::show_again);
        }
        // SAFETY: unhandled messages pass to `DefWindowProcW` with their original arguments.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn with(work: impl FnOnce(&Shell)) {
    SHELL.with(|cell| {
        if let Some(shell) = cell.get() {
            work(shell);
        }
    });
}

impl Shell {
    fn notice(&self, notice: Option<Notice>) {
        let shown = self.notice.borrow().is_some();
        match &notice {
            Some(notice) => {
                let data = self.data(Some(notice));
                // SAFETY: `data` is a complete `NOTIFYICONDATAW` for the helper's icon.
                unsafe {
                    if shown {
                        let _ = Shell_NotifyIconW(NIM_MODIFY, &raw const data);
                    } else {
                        let _ = Shell_NotifyIconW(NIM_ADD, &raw const data);
                        let _ = Shell_NotifyIconW(NIM_SETVERSION, &raw const data);
                    }
                }
            }
            None if shown => {
                let data = self.data(None);
                // SAFETY: `data` is a complete `NOTIFYICONDATAW` for the helper's icon.
                let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
            }
            None => {}
        }
        *self.notice.borrow_mut() = notice;
    }

    fn data(&self, notice: Option<&Notice>) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or_default(),
            hWnd: self.window,
            uID: ICON,
            ..NOTIFYICONDATAW::default()
        };
        if let Some(notice) = notice {
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            data.uCallbackMessage = NOTIFIED;
            data.hIcon = self.icon();
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let tip: Vec<u16> = notice
                .watching
                .encode_utf16()
                .take(data.szTip.len() - 1)
                .collect();
            data.szTip[..tip.len()].copy_from_slice(&tip);
        }
        data
    }

    fn icon(&self) -> HICON {
        let light = light_taskbar();
        let mut icon = self.icon.borrow_mut();
        if icon.as_ref().is_none_or(|icon| icon.light != light) {
            *icon = Icon::eye(light);
        }
        icon.as_ref()
            .map_or_else(HICON::default, |icon| icon.handle)
    }

    fn menu(&self, x: i32, y: i32) {
        let Some(notice) = self.notice.borrow().clone() else {
            return;
        };
        let watching = wide(&notice.watching);
        let stop = wide(&notice.stop);
        // SAFETY: the helper destroys the menu after use, and `watching` and `stop` outlive it.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            drop(AppendMenuW(
                menu,
                MF_STRING | MF_GRAYED,
                0,
                PCWSTR(watching.as_ptr()),
            ));
            drop(AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()));
            drop(AppendMenuW(menu, MF_STRING, STOP, PCWSTR(stop.as_ptr())));
            // Windows closes the menu on an outside click only while its owner window is in front.
            let _ = SetForegroundWindow(self.window);
            let _ = TrackPopupMenuEx(
                menu,
                (TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
                x,
                y,
                self.window,
                None,
            );
            drop(PostMessageW(
                Some(self.window),
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
            ));
            drop(DestroyMenu(menu));
        }
    }

    fn stop(&self) {
        drop(self.events.send(Event::Stopped));
        self.notice(None);
    }

    fn changed(&self) {
        drop(self.events.send(Event::Changed));
    }

    fn clipboard_changed(&self) {
        drop(self.events.send(Event::ClipboardChanged));
    }

    fn repaint(&self) {
        let notice = self.notice.borrow().clone();
        if notice.is_some() {
            self.notice(notice);
        }
    }

    fn show_again(&self) {
        let notice = self.notice.borrow_mut().take();
        if notice.is_some() {
            self.notice(notice);
        }
    }
}

struct Icon {
    handle: HICON,
    light: bool,
}

impl Icon {
    fn eye(light: bool) -> Option<Self> {
        // SAFETY: `GetSystemMetrics` takes no pointers.
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let pixels = eye(usize::try_from(size).ok()?, if light { 0 } else { 255 });
        let header = BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        };
        let info = BITMAPINFO {
            bmiHeader: header,
            ..BITMAPINFO::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: `pixels` fills the color bitmap, and `clear` holds the mask's word-aligned rows.
        unsafe {
            let colour = CreateDIBSection(
                None,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                None,
                0,
            )
            .ok()?;
            bits.cast::<u8>()
                .copy_from_nonoverlapping(pixels.as_ptr(), pixels.len());
            let rows = usize::try_from(size).ok()?;
            let clear = vec![0_u8; rows.div_ceil(16) * 2 * rows];
            let mask = CreateBitmap(size, size, 1, 1, Some(clear.as_ptr().cast()));
            let parts = ICONINFO {
                fIcon: true.into(),
                hbmMask: mask,
                hbmColor: colour,
                ..ICONINFO::default()
            };
            let made = CreateIconIndirect(&raw const parts);
            let _ = DeleteObject(HGDIOBJ(colour.0));
            let _ = DeleteObject(HGDIOBJ(mask.0));
            Some(Self {
                handle: made.ok()?,
                light,
            })
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the helper made the icon and destroys it once.
        drop(unsafe { DestroyIcon(self.handle) });
    }
}

fn eye(size: usize, ink: u8) -> Vec<u8> {
    let half = number(size) / 2.0;
    let (radius, offset) = (1.06, 0.56);
    let stroke = (1.4 / half).max(0.12);
    let pupil = 0.3;
    let mut pixels = Vec::with_capacity(size * size * 4);
    for row in 0..size {
        for column in 0..size {
            let x = (number(column) + 0.5 - half) / half;
            let y = (number(row) + 0.5 - half) / half;
            let lens = (x.hypot(y - offset) - radius).max(x.hypot(y + offset) - radius);
            let shape = (lens.abs() - stroke / 2.0).min(x.hypot(y) - pupil);
            let cover = shape.mul_add(-half, 0.5).clamp(0.0, 1.0);
            let alpha = (cover * 255.0).round() as u8;
            pixels.extend_from_slice(&[ink, ink, ink, alpha]);
        }
    }
    pixels
}

fn light_taskbar() -> bool {
    let mut light = 0_u32;
    let mut size = u32::try_from(size_of::<u32>()).unwrap_or_default();
    // SAFETY: `light` has room for the DWORD that `size` declares.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&raw mut size),
        )
    };
    read == ERROR_SUCCESS && light == 1
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn number(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

fn low(parameter: usize) -> i32 {
    i32::from(i16::from_le_bytes([
        parameter.to_le_bytes()[0],
        parameter.to_le_bytes()[1],
    ]))
}

fn high(parameter: usize) -> i32 {
    i32::from(i16::from_le_bytes([
        parameter.to_le_bytes()[2],
        parameter.to_le_bytes()[3],
    ]))
}
