use std::io;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

pub struct Awake {
    _held: imp::Awake,
}

impl Awake {
    pub fn hold(reason: &str) -> io::Result<Self> {
        imp::Awake::hold(reason).map(|held| Self { _held: held })
    }
}

pub enum Sleep {
    Starts,
    Ended,
}

pub fn on_battery() -> bool {
    imp::on_battery()
}

pub fn sleeps_with_its_screen() -> bool {
    imp::sleeps_with_its_screen()
}

pub fn can_sleep() -> io::Result<()> {
    imp::can_sleep()
}

pub fn sleep() -> io::Result<Sleep> {
    imp::sleep()
}
