//! The desktop of the person who runs Kodosi on a Linux computer. The host finds it also when it
//! started outside the desktop, as in an SSH login, so how Kodosi started does not decide whether
//! it shares the screen.

use std::{
    collections::HashMap,
    ffi::OsString,
    os::unix::{ffi::OsStringExt, fs::MetadataExt, net::UnixStream},
    path::PathBuf,
};

use tokio::process::Command;

/// What a program needs to reach a desktop.
const VARIABLES: [&str; 6] = [
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
];

/// A desktop of the person that runs on this computer now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    x11: bool,
    variables: Vec<(&'static str, OsString)>,
}

impl Desktop {
    /// The desktop that this program runs in, else the desktop of another program of the same
    /// person. A server has neither.
    pub fn find() -> Option<Self> {
        let own = VARIABLES
            .into_iter()
            .filter_map(|name| Some((name, std::env::var_os(name)?)))
            .collect();
        Self::of(own, false).or_else(Self::of_another_program)
    }

    /// Whether the desktop runs on X11, where Kodosi Screen captures it through the X server, not
    /// on Wayland, where the desktop's portal shares it.
    pub const fn on_x11(&self) -> bool {
        self.x11
    }

    /// Brings the program that `command` starts into the desktop.
    pub(crate) fn enter(&self, command: &mut Command) {
        for name in VARIABLES {
            command.env_remove(name);
        }
        command.envs(self.variables.iter().map(|(name, value)| (name, value)));
    }

    /// The desktop that `variables` reach. Another program counts only when it names its desktop,
    /// such as `XFCE`, `KDE` or `GNOME`: a program outside a desktop can have a display too, as the
    /// virtual one of a server's browser tests.
    fn of(mut variables: HashMap<&'static str, OsString>, named: bool) -> Option<Self> {
        if named
            && variables
                .get("XDG_CURRENT_DESKTOP")
                .is_none_or(|name| name.is_empty())
        {
            return None;
        }
        let compositor = variables.get("WAYLAND_DISPLAY").map(|display| {
            let display = PathBuf::from(display);
            if display.is_absolute() {
                display
            } else {
                variables
                    .get("XDG_RUNTIME_DIR")
                    .cloned()
                    .or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))
                    .map_or_default(PathBuf::from)
                    .join(display)
            }
        });
        if compositor.is_some_and(|socket| UnixStream::connect(socket).is_ok()) {
            return Some(Self {
                x11: false,
                variables: variables.into_iter().collect(),
            });
        }
        variables.remove("WAYLAND_DISPLAY");
        variables
            .get("DISPLAY")
            .and_then(|display| crate::local_display(display.to_str()?))
            .is_some_and(crate::x_server_answers)
            .then(|| Self {
                x11: true,
                variables: variables.into_iter().collect(),
            })
    }

    fn of_another_program() -> Option<Self> {
        let person = std::fs::metadata("/proc/self").ok()?.uid();
        std::fs::read_dir("/proc")
            .ok()?
            .flatten()
            .find_map(|program| {
                program.file_name().to_str()?.parse::<u32>().ok()?;
                if program.metadata().ok()?.uid() != person {
                    return None;
                }
                let environment = std::fs::read(program.path().join("environ")).ok()?;
                Self::of(variables_of(&environment), true)
            })
    }
}

/// The variables of `VARIABLES` in a program's environment as `/proc` gives it.
fn variables_of(environment: &[u8]) -> HashMap<&'static str, OsString> {
    environment
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let equals = entry.iter().position(|byte| *byte == b'=')?;
            let (name, value) = entry.split_at(equals);
            let name = VARIABLES
                .into_iter()
                .find(|variable| variable.as_bytes() == name)?;
            Some((name, OsString::from_vec(value[1..].to_vec())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::os::{
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener},
    };

    use super::{Desktop, variables_of};

    fn x_server(number: u32) -> UnixListener {
        let name = format!("/tmp/.X11-unix/X{number}");
        UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn only_a_program_in_a_desktop_brings_its_display() {
        let number = 61_000 + std::process::id() % 4_000;
        let _server = x_server(number);
        let desktop = format!(
            "HOME=/home/someone\0XDG_CURRENT_DESKTOP=XFCE\0DISPLAY=:{number}\0XAUTHORITY=/home/someone/.Xauthority\0"
        );
        let desktop = Desktop::of(variables_of(desktop.as_bytes()), true).unwrap();
        assert!(desktop.on_x11());
        assert!(
            desktop
                .variables
                .contains(&("XAUTHORITY", "/home/someone/.Xauthority".into()))
        );
        let tests = format!("HOME=/home/someone\0DISPLAY=:{number}\0");
        assert_eq!(
            Desktop::of(variables_of(tests.as_bytes()), true),
            None,
            "a virtual display without a desktop, as a server's"
        );
    }

    #[test]
    fn a_wayland_desktop_counts_while_its_compositor_answers() {
        let folder = tempfile::tempdir().unwrap();
        let session = format!(
            "XDG_CURRENT_DESKTOP=KDE\0XDG_RUNTIME_DIR={}\0WAYLAND_DISPLAY=wayland-0\0",
            folder.path().display()
        );
        assert_eq!(Desktop::of(variables_of(session.as_bytes()), true), None);
        let _compositor = UnixListener::bind(folder.path().join("wayland-0")).unwrap();
        let desktop = Desktop::of(variables_of(session.as_bytes()), true).unwrap();
        assert!(!desktop.on_x11());
    }
}
