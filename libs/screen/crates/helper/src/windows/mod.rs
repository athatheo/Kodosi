mod app;
mod capture;
mod clipboard;
mod hand;
mod input;
mod keys;
mod pointer;
mod power;
mod session;
mod sources;

use std::ffi::OsString;

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

pub(crate) fn run() {
    let Some(token) = token(std::env::args_os().skip(1)) else {
        return;
    };
    // SAFETY: the helper has no window yet.
    drop(unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) });
    app::run(token);
}

fn token(mut arguments: impl Iterator<Item = OsString>) -> Option<String> {
    let mut token = None;
    while let Some(argument) = arguments.next() {
        if argument == "--token" {
            token = arguments.next().and_then(|token| token.into_string().ok());
        }
    }
    token
}
