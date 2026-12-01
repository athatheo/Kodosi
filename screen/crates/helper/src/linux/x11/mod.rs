//! The helper on X11, with every desktop there, also one on a server that people reach over RDP or
//! VNC. The X server shows the screen through a pixmap in shared memory, which it fills only where
//! the screen changed, and plays viewers' input as its test devices. X11 asks nobody first, so the
//! switch in Kodosi on the computer is the person's word, as on Windows. One connection captures
//! on a thread of its own; another one plays input, keeps the clipboard and lists the displays.

mod capture;
mod desk;
mod keys;
mod session;

use std::{
    fmt,
    io::{self, Read as _, Write as _},
    os::{fd::AsFd, unix::net::UnixStream},
    path::Path,
    time::Duration,
};

use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
pub(super) use session::serve;
use tokio::sync::mpsc;
use x11rb::{
    reexports::x11rb_protocol::{
        connect::Connect,
        parse_display::parse_display,
        xauth::{Family, get_auth},
    },
    rust_connection::{DefaultStream, RustConnection},
};

use self::session::Event;

/// How long the X server has to take a new connection.
const SETUP_LIMIT: Duration = Duration::from_secs(5);

/// The X server that the host found the desktop on, as `<pid>:<uid>`. The helper connects to it
/// alone: a server that answers on the display after it went may be another account's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Server {
    pid: i32,
    uid: u32,
}

impl Server {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (pid, uid) = text.split_once(':')?;
        Some(Self {
            pid: pid.parse().ok()?,
            uid: uid.parse().ok()?,
        })
    }

    /// A connection to the server through the socket of `DISPLAY`, and the number of its screen.
    fn connect(self) -> Result<(RustConnection, usize), Unreached> {
        let display = parse_display(None).map_err(|error| Unreached::Refused(problem(error)))?;
        let socket = self.reach(Path::new(&format!("/tmp/.X11-unix/X{}", display.display)))?;
        let refused = |error: io::Error| {
            Unreached::Refused(match error.kind() {
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                    "the X server does not answer".to_owned()
                }
                _ => problem(error),
            })
        };
        socket
            .set_read_timeout(Some(SETUP_LIMIT))
            .map_err(refused)?;
        socket
            .set_write_timeout(Some(SETUP_LIMIT))
            .map_err(refused)?;
        let host = rustix::system::uname();
        let (name, data) = get_auth(Family::LOCAL, host.nodename().to_bytes(), display.display)
            .ok()
            .flatten()
            .unwrap_or_default();
        let (mut setup, request) = Connect::with_authorization(name, data);
        (&socket).write_all(&request).map_err(refused)?;
        loop {
            let read = match (&socket).read(setup.buffer()) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                read => read.map_err(refused)?,
            };
            if read == 0 {
                return Err(Unreached::Refused(
                    "the X server closed the connection".to_owned(),
                ));
            }
            if setup.advance(read) {
                break;
            }
        }
        let setup = setup
            .into_setup()
            .map_err(|error| Unreached::Refused(problem(error)))?;
        let screen = usize::from(display.screen);
        if screen >= setup.roots.len() {
            return Err(Unreached::Refused(
                "the X server has no such screen".to_owned(),
            ));
        }
        let (stream, _) = DefaultStream::from_unix_stream(socket).map_err(refused)?;
        let x = RustConnection::for_connected_stream(stream, setup)
            .map_err(|error| Unreached::Refused(problem(error)))?;
        Ok((x, screen))
    }

    /// The socket at `path`, when this server listens there. The connection does not wait, as
    /// one that a listener never takes would wait forever.
    fn reach(self, path: &Path) -> Result<UnixStream, Unreached> {
        let socket = rustix::net::socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
            None,
        )
        .map_err(|_| Unreached::Gone)?;
        let address = SocketAddrUnix::new(path).map_err(|_| Unreached::Gone)?;
        rustix::net::connect(&socket, &address).map_err(|_| Unreached::Gone)?;
        if !self.listens(&socket) {
            return Err(Unreached::Gone);
        }
        let socket = UnixStream::from(socket);
        socket
            .set_nonblocking(false)
            .map_err(|error| Unreached::Refused(problem(error)))?;
        Ok(socket)
    }

    /// Whether this server is the peer of `socket`.
    fn listens(self, socket: impl AsFd) -> bool {
        rustix::net::sockopt::socket_peercred(socket)
            .is_ok_and(|peer| peer.pid.as_raw_pid() == self.pid && peer.uid.as_raw() == self.uid)
    }
}

/// Why the helper has no connection to the X server.
pub(super) enum Unreached {
    /// Neither the server that the host found nor any other answers on the display, or another
    /// server does.
    Gone,
    /// The server did not take the connection.
    Refused(String),
}

impl Unreached {
    /// What went wrong, for the host. A server that is gone also tells the session, which quits
    /// so that the host finds the account's screen again.
    fn report(self, events: &mpsc::UnboundedSender<Event>) -> String {
        if matches!(self, Self::Gone) {
            drop(events.send(Event::Gone));
        }
        self.to_string()
    }
}

impl fmt::Display for Unreached {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => formatter.write_str("the X server of the desktop left its display"),
            Self::Refused(problem) => formatter.write_str(problem),
        }
    }
}

/// A display as the X server places it on its screen, in pixels, which are its points: X11 knows
/// no scale of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Monitor {
    pub(super) x: i16,
    pub(super) y: i16,
    pub(super) width: u16,
    pub(super) height: u16,
}

impl Monitor {
    fn origin(self) -> (f64, f64) {
        (f64::from(self.x), f64::from(self.y))
    }

    fn size(self) -> (f64, f64) {
        (f64::from(self.width), f64::from(self.height))
    }

    fn pixels(self) -> usize {
        usize::from(self.width) * usize::from(self.height)
    }
}

/// What the X server said wrong, for the host.
fn problem(error: impl fmt::Display) -> String {
    format!("the X server: {error}")
}

#[cfg(test)]
mod tests {
    use std::os::unix::{fs::MetadataExt as _, net::UnixStream};

    use super::Server;

    #[test]
    fn only_the_x_server_that_the_host_found_is_reached() {
        let (helper, _server) = UnixStream::pair().unwrap();
        let found = Server {
            pid: i32::try_from(std::process::id()).unwrap(),
            uid: std::fs::metadata("/proc/self").unwrap().uid(),
        };
        assert!(found.listens(&helper));
        assert!(
            !Server {
                pid: found.pid + 1,
                ..found
            }
            .listens(&helper),
            "another server, also of the same account"
        );
        assert!(
            !Server {
                uid: found.uid + 1,
                ..found
            }
            .listens(&helper),
            "a server of another account"
        );
    }
}
