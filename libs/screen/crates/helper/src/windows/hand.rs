use std::{cell::OnceCell, sync::mpsc, thread::JoinHandle};

use tokio::sync::mpsc::UnboundedSender;
use windows::Win32::{
    Foundation::{HINSTANCE, LPARAM, LRESULT, POINT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED,
        MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN,
        WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
        WM_XBUTTONDOWN,
    },
};

use crate::touch;

pub(super) enum Press {
    Key,
    Pointer(POINT),
}

thread_local! {
    static PRESSES: OnceCell<UnboundedSender<Press>> = const { OnceCell::new() };
}

fn pressed(press: Press) {
    PRESSES.with(|out| {
        if let Some(out) = out.get() {
            drop(out.send(press));
        }
    });
}

/// Windows delays all input until these hooks return. Do not query a window here.
pub(super) struct Listening {
    thread: u32,
    listener: Option<JoinHandle<()>>,
}

impl Listening {
    pub(super) fn start(presses: UnboundedSender<Press>) -> Option<Self> {
        let (ready, started) = mpsc::channel();
        let listener = std::thread::Builder::new()
            .name("kodosi-screen-hand".to_owned())
            .spawn(move || {
                PRESSES.with(|slot| {
                    slot.get_or_init(|| presses);
                });
                listen(&ready);
            })
            .ok()?;
        let thread = started.recv().ok().flatten();
        let listening = Self {
            thread: thread.unwrap_or_default(),
            listener: Some(listener),
        };
        thread.map(|_| listening)
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // SAFETY: `WM_QUIT` carries no pointers, and `self.thread` has a message queue.
        drop(unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) });
        if let Some(listener) = self.listener.take() {
            drop(listener.join());
        }
    }
}

fn listen(ready: &mpsc::Sender<Option<u32>>) {
    let mut message = MSG::default();
    // SAFETY: `message` is valid to write, and peeking creates this thread's message queue.
    let _ = unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: `mouse` and `keyboard` live in the helper's module and only read their input.
    let hooks = unsafe {
        let module = GetModuleHandleW(None).ok().map(HINSTANCE::from);
        (
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0),
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0),
        )
    };
    let (Ok(mouse), Ok(keyboard)) = hooks else {
        let _ = ready.send(None);
        return;
    };
    // SAFETY: `GetCurrentThreadId` takes no arguments.
    let _ = ready.send(Some(unsafe { GetCurrentThreadId() }));
    // SAFETY: `message` is valid to write, and the hook procedures run inside this loop.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {}
    // SAFETY: `mouse` and `keyboard` are the hooks installed above, each removed once.
    unsafe {
        drop(UnhookWindowsHookEx(mouse));
        drop(UnhookWindowsHookEx(keyboard));
    }
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == i32::try_from(HC_ACTION).unwrap_or_default() {
        // SAFETY: for `HC_ACTION`, `lparam` points to an `MSLLHOOKSTRUCT`.
        let input = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if input.flags & LLMHF_INJECTED == 0 {
            touch::touched();
            if matches!(
                wparam.0 as u32,
                WM_LBUTTONDOWN
                    | WM_MBUTTONDOWN
                    | WM_RBUTTONDOWN
                    | WM_XBUTTONDOWN
                    | WM_MOUSEWHEEL
                    | WM_MOUSEHWHEEL
            ) {
                pressed(Press::Pointer(input.pt));
            }
        }
    }
    // SAFETY: the arguments pass on unchanged from the hook's caller.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == i32::try_from(HC_ACTION).unwrap_or_default() {
        // SAFETY: for `HC_ACTION`, `lparam` points to a `KBDLLHOOKSTRUCT`.
        let input = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if input.flags.0 & LLKHF_INJECTED.0 == 0 {
            touch::touched();
            if matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                pressed(Press::Key);
            }
        }
    }
    // SAFETY: the arguments pass on unchanged from the hook's caller.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
