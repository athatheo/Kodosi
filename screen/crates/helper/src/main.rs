#![cfg_attr(windows, windows_subsystem = "windows")]

mod common;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

fn main() {
    #[cfg(target_os = "macos")]
    mac::run();
    #[cfg(target_os = "linux")]
    linux::run();
    #[cfg(windows)]
    windows::run();
}
