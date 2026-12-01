//! A computer's screens as video streams for its owner's other devices: the host side that the
//! runtime uses, and the messages to the "Kodosi Screen" helper that captures them.

#[cfg(all(target_os = "linux", feature = "host"))]
mod desktop;
#[cfg(target_os = "macos")]
pub mod handover;
pub mod link;
#[cfg(target_os = "macos")]
pub mod signature;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod live;
#[cfg(feature = "host")]
mod wire;

#[cfg(all(target_os = "linux", feature = "host"))]
pub use desktop::{Desktop, InstalledDesktop, Screen};
#[cfg(feature = "host")]
pub use host::{Error, Pipe, Screens, Settings};
pub use link::{Notice, Question};
#[cfg(feature = "host")]
pub use live::Wanted;
pub use stream::viewer::Viewer;

/// Whether the computer's desktop runs on X11, where Kodosi Screen captures it through the X
/// server. Elsewhere on Linux, the desktop's portal shares it, as on Wayland.
///
/// A server has no desktop even when `DISPLAY` names one: SSH forwards a display of another
/// computer (`localhost:10.0`), and a session can keep the name of an X server that stopped.
#[cfg(target_os = "linux")]
pub fn on_x11() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none()
        && std::env::var("DISPLAY")
            .ok()
            .and_then(|display| local_display(&display))
            .is_some_and(x_server_answers)
}

/// The number of a display of this computer: `:0`, `:1.0` or `unix:2`.
#[cfg(any(target_os = "linux", test))]
fn local_display(display: &str) -> Option<u32> {
    let (host, rest) = display.split_once(':')?;
    if !host.is_empty() && host != "unix" {
        return None;
    }
    rest.split('.').next()?.parse().ok()
}

/// Whether an X server listens on the display, where X clients on Linux reach it: its abstract
/// socket, else its socket in the file system.
#[cfg(target_os = "linux")]
fn x_server_answers(number: u32) -> bool {
    use std::os::{
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixStream},
    };
    let path = format!("/tmp/.X11-unix/X{number}");
    SocketAddr::from_abstract_name(path.as_bytes())
        .and_then(|name| UnixStream::connect_addr(&name))
        .or_else(|_| UnixStream::connect(&path))
        .is_ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_display_of_this_computer_can_be_its_desktop() {
        assert_eq!(super::local_display(":0"), Some(0));
        assert_eq!(super::local_display(":1.0"), Some(1));
        assert_eq!(super::local_display("unix:10"), Some(10));
        assert_eq!(super::local_display("localhost:10.0"), None);
        assert_eq!(super::local_display("studio:0"), None);
        assert_eq!(super::local_display(""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_display_counts_only_while_its_x_server_answers() {
        use std::os::{
            linux::net::SocketAddrExt,
            unix::net::{SocketAddr, UnixListener},
        };
        let number = 60_000 + std::process::id() % 5_000;
        assert!(!super::x_server_answers(number));
        let name = format!("/tmp/.X11-unix/X{number}");
        let _server =
            UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).unwrap())
                .unwrap();
        assert!(super::x_server_answers(number));
    }
}
