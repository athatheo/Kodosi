//! The screen of the Linux account that runs Kodosi: the account's own display, else its installed
//! desktop on a virtual screen that Kodosi starts. A server has neither. How Kodosi started, by the
//! app or in an SSH login, does not matter.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    fmt::Write as _,
    fs::DirBuilder,
    io::{self, Write as _},
    os::{
        fd::OwnedFd,
        unix::{
            ffi::OsStringExt,
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use rustix::{
    io::Errno,
    net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, UCred},
    process::{Pid, Uid},
};
use tokio::{
    io::{AsyncBufReadExt as _, BufReader},
    process::{Child, ChildStdin, Command},
    sync::watch,
    task::JoinHandle,
};

/// What a program needs to reach a desktop: its display, the desktop's session bus, and the
/// login session that the desktop runs in.
const VARIABLES: [&str; 8] = [
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_ID",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Where X servers listen, as Kodosi Screen's X library reaches them.
const X11_SOCKETS: &str = "/tmp/.X11-unix";

/// Where logind keeps the login sessions of the computer.
const LOGIN_SESSIONS: &str = "/run/systemd/sessions";

/// Where Linux tells about each process.
const PROCESSES: &str = "/proc";

/// Marks the X server of a virtual screen that Kodosi started, which is never a display of the
/// account. The desktop on it does not get the mark: desktops hand their environment on to the
/// services of the account, and the mark would then reach the services of a real display.
const VIRTUAL_SCREEN: &str = "KODOSI_VIRTUAL_SCREEN";

/// The first display number of a virtual screen, above the ones of sign-in screens, xrdp and VNC.
const FIRST_NUMBER: u32 = 100;

/// How long the X server of a virtual screen has to answer.
const SERVER_START: Duration = Duration::from_secs(10);

/// The `Xsession` of the distribution, Debian's or Fedora's, which display managers start a
/// desktop through so that it starts as after a sign-in.
const XSESSIONS: [&str; 2] = ["/etc/X11/Xsession", "/etc/X11/xinit/Xsession"];

/// Desktops that want a GPU and a login session, which a virtual screen lacks, so they start only
/// where the account has no other desktop.
const HEAVY: [&str; 2] = ["GNOME", "KDE"];

/// How long a virtual screen stays after the last helper that showed it quit: its apps stay open
/// for a return, and its memory frees after.
const STAYS: Duration = Duration::from_mins(10);

/// Runs a desktop on a virtual screen, with a runtime folder that holds the cookie of its X server.
/// It starts the X server and says `ready` once the server answers. Through the account's user bus,
/// it runs the desktop as a systemd service of the account, with a message bus of its own and that
/// runtime folder: the desktop gets the account's environment from systemd, without the identity of
/// another session, and what it starts at runtime, such as agents, mounts and the settings that it
/// hands on, stays inside the virtual screen. When the desktop ends, the standard input of the
/// script closes, as when the host ends in any way, or the script is told to end, systemd ends
/// every program of the desktop. Then the script ends the X server, unmounts what the desktop
/// mounted in the runtime folder, and removes the folder.
const VIRTUAL_SCREEN_SCRIPT: &str = r#"
xvfb=$1 display=$2 runtime=$3 session=$4
shift 4
authority=$runtime/xauth
exec 3<&0 4>&1 </dev/null >/dev/null 2>&1
server= watcher= unit=
end() {
  trap '' TERM HUP INT
  [ -z "$watcher" ] || kill "$watcher"
  [ -z "$unit" ] || systemctl --user stop "$unit"
  if [ -n "$server" ]; then
    kill "$server"
    wait "$server"
  fi
  for mount in $(awk -v runtime="$runtime/" 'index($2, runtime) == 1 { print $2 }' /proc/self/mounts); do
    fusermount3 -u -z "$mount" || fusermount -u -z "$mount"
  done
  rm -rf "$runtime"
  exit
}
trap end TERM HUP INT
# An X server that starts with SIGUSR1 ignored sends its parent SIGUSR1 once it takes clients. The
# signal can come before the shell waits for it, so the shell waits a second at a time.
ready=
trap 'ready=1' USR1
(trap '' USR1; exec "$xvfb" "$display" -screen 0 1920x1080x24 -nolisten tcp -noreset -auth "$authority" 3<&- 4>&-) &
server=$!
(read -r _ <&3; kill "$server") 4>&- &
watcher=$!
while [ -z "$ready" ] && kill -0 "$server"; do
  sleep 1 3<&- 4>&- &
  wait $!
done
trap '' USR1
if [ -n "$ready" ]; then
  kill "$watcher"
  identity="WAYLAND_DISPLAY XDG_MENU_PREFIX XDG_SEAT XDG_SEAT_PATH XDG_SESSION_CLASS XDG_SESSION_ID XDG_SESSION_PATH XDG_VTNR"
  [ -n "${XDG_CURRENT_DESKTOP-}" ] || identity="$identity XDG_CURRENT_DESKTOP"
  [ -n "$session" ] || identity="$identity DESKTOP_SESSION XDG_SESSION_DESKTOP"
  export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
  unit=kodosi-screen-$$.service
  set -- dbus-run-session -- "$@"
  [ -z "${XDG_CURRENT_DESKTOP-}" ] || set -- --setenv=XDG_CURRENT_DESKTOP="$XDG_CURRENT_DESKTOP" "$@"
  [ -z "$session" ] || set -- --setenv=DESKTOP_SESSION="$session" --setenv=XDG_SESSION_DESKTOP="$session" "$@"
  systemd-run --user --quiet --wait --collect --unit="$unit" --property=TimeoutStopSec=5 \
    --property=WorkingDirectory=-"$HOME" --property=UnsetEnvironment="$identity" \
    --setenv=HOME="$HOME" --setenv=XDG_RUNTIME_DIR="$runtime" --setenv=DISPLAY="$DISPLAY" \
    --setenv=XAUTHORITY="$authority" --setenv=XDG_SESSION_TYPE=x11 "$@" 3<&- 4>&- &
  desktop=$!
  echo ready >&4
  exec 4>&-
  (read -r _ <&3; exec systemctl --user stop "$unit") &
  watcher=$!
  wait "$desktop"
fi
end
"#;

/// What the screen of this account shows.
pub enum Screen {
    /// The account's own display: on a monitor, or a desktop that RDP or VNC shows.
    Display(Desktop),
    /// The account has no display, so Kodosi starts this installed desktop on a virtual screen.
    Virtual(InstalledDesktop),
}

impl Screen {
    /// The screen of this account. A server has none: no display, and no desktop to start.
    pub fn find() -> Option<Self> {
        Desktop::find()
            .map(Self::Display)
            .or_else(|| InstalledDesktop::find().map(Self::Virtual))
    }
}

/// Where the computer keeps the sockets of its X servers, its login sessions and its processes.
struct Places {
    sockets: PathBuf,
    sessions: PathBuf,
    processes: PathBuf,
}

impl Places {
    fn computer() -> Self {
        Self {
            sockets: PathBuf::from(X11_SOCKETS),
            sessions: PathBuf::from(LOGIN_SESSIONS),
            processes: PathBuf::from(PROCESSES),
        }
    }
}

/// A desktop of the person that runs on this computer now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    /// The X server of a desktop on X11, which alone the helper connects to.
    x11: Option<UCred>,
    variables: Vec<(&'static str, OsString)>,
}

impl Desktop {
    /// The desktop that this program runs in, else the desktop of another program of the same
    /// person.
    fn find() -> Option<Self> {
        let places = Places::computer();
        let own = VARIABLES
            .into_iter()
            .filter_map(|name| Some((name, std::env::var_os(name)?)))
            .collect();
        Self::of(own, false, &places).or_else(|| Self::of_another_program(&places))
    }

    /// Whether the desktop runs on X11, where Kodosi Screen captures it through the X server, not
    /// on Wayland, where the desktop's portal shares it.
    pub const fn on_x11(&self) -> bool {
        self.x11.is_some()
    }

    /// Brings the program that `command` starts into the desktop.
    fn enter(&self, command: &mut Command) {
        for name in VARIABLES {
            command.env_remove(name);
        }
        command.envs(self.variables.iter().map(|(name, value)| (name, value)));
    }

    /// Brings the helper into the desktop, on X11 with the X server that the host found: once it
    /// went, another server that answers on the display may be another account's.
    pub(crate) fn enter_helper(&self, helper: &mut Command) {
        self.enter(helper);
        if let Some(server) = self.x11 {
            helper.arg("--x11").arg(format!(
                "{}:{}",
                server.pid.as_raw_pid(),
                server.uid.as_raw()
            ));
        }
    }

    /// The desktop that `variables` reach. Another program counts only when it names its desktop,
    /// such as `XFCE`, `KDE` or `GNOME`: a program outside a desktop can have a display too, as the
    /// virtual one of a server's browser tests. A Wayland desktop counts only through its
    /// compositor, as the X server that it runs for X11 programs shows none of the others.
    fn of(
        variables: BTreeMap<&'static str, OsString>,
        named: bool,
        places: &Places,
    ) -> Option<Self> {
        if named
            && variables
                .get("XDG_CURRENT_DESKTOP")
                .is_none_or(|name| name.is_empty())
        {
            return None;
        }
        if let Some(display) = variables.get("WAYLAND_DISPLAY") {
            let display = PathBuf::from(display);
            let compositor = if display.is_absolute() {
                display
            } else {
                variables
                    .get("XDG_RUNTIME_DIR")
                    .cloned()
                    .or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))
                    .map_or_default(PathBuf::from)
                    .join(display)
            };
            return UnixStream::connect(compositor).is_ok().then(|| Self {
                x11: None,
                variables: variables.into_iter().collect(),
            });
        }
        if variables
            .get("XDG_SESSION_TYPE")
            .is_some_and(|session| session == "wayland")
        {
            return None;
        }
        let number = local_display(variables.get("DISPLAY")?.to_str()?)?;
        let server = x_server(&places.sockets, number)?;
        of_account(&server, rustix::process::getuid(), number, places).then(|| Self {
            x11: Some(server),
            variables: variables.into_iter().collect(),
        })
    }

    fn of_another_program(places: &Places) -> Option<Self> {
        let person = std::fs::metadata(places.processes.join("self")).ok()?.uid();
        let mut tried = HashSet::new();
        std::fs::read_dir(&places.processes)
            .ok()?
            .flatten()
            .find_map(|program| {
                program.file_name().to_str()?.parse::<u32>().ok()?;
                if program.metadata().ok()?.uid() != person {
                    return None;
                }
                let environment = std::fs::read(program.path().join("environ")).ok()?;
                let variables = variables_of(&environment);
                if !tried.insert(variables.clone()) {
                    return None;
                }
                Self::of(variables, true, places)
            })
    }

    /// The desktop on the virtual screen of display `number`, whose X server is known once it
    /// answers.
    fn of_virtual_screen(number: u32, authority: &Path, names: Option<&str>) -> Self {
        let mut variables = vec![
            ("DISPLAY", OsString::from(format!(":{number}"))),
            ("XAUTHORITY", authority.as_os_str().to_owned()),
            ("XDG_SESSION_TYPE", OsString::from("x11")),
        ];
        variables.extend(names.map(|names| ("XDG_CURRENT_DESKTOP", OsString::from(names))));
        variables
            .extend(std::env::var_os("XDG_RUNTIME_DIR").map(|folder| ("XDG_RUNTIME_DIR", folder)));
        Self {
            x11: None,
            variables,
        }
    }
}

/// The number of a display of this computer: `:0`, `:1.0` or `unix:2`.
fn local_display(display: &str) -> Option<u32> {
    let (host, rest) = display.split_once(':')?;
    if !host.is_empty() && host != "unix" {
        return None;
    }
    rest.split('.').next()?.parse().ok()
}

/// The account and the process of the X server of display `number`, where Kodosi Screen reaches
/// it: its socket in the file system.
fn x_server(sockets: &Path, number: u32) -> Option<UCred> {
    let address = SocketAddrUnix::new(sockets.join(format!("X{number}"))).ok()?;
    rustix::net::sockopt::socket_peercred(reach(&address).ok()?).ok()
}

/// A connection to a socket that does not wait: one that a listener never takes would wait
/// forever.
fn reach(address: &SocketAddrUnix) -> rustix::io::Result<OwnedFd> {
    let socket = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    rustix::net::connect(&socket, address)?;
    Ok(socket)
}

/// Whether the X server that runs as `server` shows a display of the account `own`. Another
/// account's server would show the account's devices someone else's desktop, and take their keys
/// and clipboard. The account's own server counts unless it is a virtual screen of Kodosi's. A
/// server of root counts for a login session of the account on its display, as display managers
/// run it, inside a login session of the account, as `startx` runs it through the root wrapper of
/// Xorg, or on a computer without logind, which cannot tell.
fn of_account(server: &UCred, own: Uid, number: u32, places: &Places) -> bool {
    if server.uid == own {
        return !marked(&places.processes, server.pid);
    }
    server.uid.is_root()
        && (!places.sessions.is_dir()
            || logged_in(&places.sessions, own, number)
            || std::fs::read_to_string(
                places
                    .processes
                    .join(server.pid.as_raw_pid().to_string())
                    .join("cgroup"),
            )
            .is_ok_and(|cgroup| in_login_session(&cgroup, own)))
}

/// Whether Kodosi started process `server` as the X server of a virtual screen.
fn marked(processes: &Path, server: Pid) -> bool {
    std::fs::read(
        processes
            .join(server.as_raw_pid().to_string())
            .join("environ"),
    )
    .is_ok_and(|environment| {
        environment.split(|byte| *byte == 0).any(|entry| {
            entry
                .strip_prefix(VIRTUAL_SCREEN.as_bytes())
                .is_some_and(|value| value.starts_with(b"="))
        })
    })
}

/// Whether a process whose control groups `cgroup` lists, as `/proc` gives them, runs in a login
/// session of the account `own`: systemd keeps each session in a scope in the slice of its account.
fn in_login_session(cgroup: &str, own: Uid) -> bool {
    let slice = format!("user-{}.slice", own.as_raw());
    cgroup.lines().any(|group| {
        let path = group.splitn(3, ':').nth(2).unwrap_or_default();
        let mut parts = path.split('/').skip_while(|part| *part != slice).skip(1);
        parts
            .next()
            .and_then(|part| part.strip_prefix("session-")?.strip_suffix(".scope"))
            .is_some()
    })
}

/// Whether a login session of the account `own` that logind keeps in `sessions` is on display
/// `number`.
fn logged_in(sessions: &Path, own: Uid, number: u32) -> bool {
    std::fs::read_dir(sessions).is_ok_and(|listed| {
        listed.flatten().any(|session| {
            let Ok(state) = std::fs::read_to_string(session.path()) else {
                return false;
            };
            let field = |name: &str| {
                state
                    .lines()
                    .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            };
            field("UID").and_then(|uid| uid.parse().ok()) == Some(own.as_raw())
                && field("STATE") != Some("closing")
                && field("DISPLAY").and_then(local_display) == Some(number)
        })
    })
}

/// An installed desktop of the account, which Kodosi can start on a virtual screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledDesktop {
    start: Start,
    /// The distribution's `Xsession`.
    wrapper: Option<PathBuf>,
    /// Xvfb, the X server of a virtual screen.
    server: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Start {
    /// The account's own X session file, which runs as a shell script when it is not a program,
    /// as on Debian.
    Own { file: PathBuf, program: bool },
    /// The session file of an installed desktop: its name, such as `xfce`, the command that
    /// starts it, and the names of the desktop, such as `XFCE`. The account's own X session sets
    /// its names itself.
    Session {
        name: String,
        exec: String,
        names: Option<String>,
    },
}

impl Start {
    /// The desktop that a session file starts, when it is installed and meant to be chosen.
    fn of_file(name: &str, file: &str) -> Option<Self> {
        let entry = group(file, "Desktop Entry");
        let exec = entry.get("Exec")?;
        if *exec == "default"
            || ["Hidden", "NoDisplay"]
                .into_iter()
                .any(|key| entry.get(key) == Some(&"true"))
        {
            return None;
        }
        if let Some(try_exec) = entry.get("TryExec") {
            installed(try_exec)?;
        }
        Some(Self::Session {
            name: name.to_owned(),
            exec: (*exec).to_owned(),
            names: entry
                .get("DesktopNames")
                .map(|names| names.trim_end_matches(';').replace(';', ":")),
        })
    }

    /// The command line that starts the desktop, as the distribution's `Xsession` takes it.
    fn line(&self) -> OsString {
        match self {
            Self::Own {
                file,
                program: true,
            } => file.clone().into_os_string(),
            Self::Own {
                file,
                program: false,
            } => {
                let mut line = OsString::from("sh ");
                line.push(file);
                line
            }
            Self::Session { exec, .. } => OsString::from(exec),
        }
    }

    fn heavy(&self) -> bool {
        matches!(self, Self::Session { names: Some(names), .. }
            if names.split(':').any(|name| HEAVY.contains(&name)))
    }
}

impl InstalledDesktop {
    /// The desktop to start on a virtual screen, while Xvfb is installed and the account's systemd
    /// user manager runs: only systemd ends every program of a desktop. Desktops that run only on
    /// Wayland do not start on a virtual screen.
    fn find() -> Option<Self> {
        let server = installed("Xvfb")?;
        installed("dbus-run-session")?;
        installed("systemd-run")?;
        let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        if !["bus", "systemd/private"].into_iter().all(|socket| {
            std::fs::metadata(runtime.join(socket)).is_ok_and(|file| file.file_type().is_socket())
        }) {
            return None;
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let dmrc = home
            .as_ref()
            .and_then(|home| std::fs::read_to_string(home.join(".dmrc")).ok());
        let chosen = dmrc
            .as_deref()
            .and_then(|dmrc| group(dmrc, "Desktop").get("Session").copied());
        let own = home.map(|home| home.join(".xsession"));
        let start = choose(chosen, own.as_deref(), &x11_desktops())?;
        let wrapper = XSESSIONS
            .into_iter()
            .map(PathBuf::from)
            .find(|wrapper| executable(wrapper));
        Some(Self {
            start,
            wrapper,
            server,
        })
    }

    fn names(&self) -> Option<&str> {
        match &self.start {
            Start::Session { names, .. } => names.as_deref(),
            Start::Own { .. } => None,
        }
    }

    /// The name of the desktop's session, for `DESKTOP_SESSION`.
    fn session(&self) -> Option<&str> {
        match &self.start {
            Start::Session { name, .. } => Some(name),
            Start::Own { .. } => None,
        }
    }

    /// What starts the desktop: the distribution's `Xsession`, as display managers start it, else
    /// the desktop by itself.
    fn command(&self) -> Vec<OsString> {
        match (&self.wrapper, &self.start) {
            (Some(wrapper), start) => vec![wrapper.clone().into_os_string(), start.line()],
            (None, Start::Session { exec, .. }) => {
                ["/bin/sh", "-c", exec].map(OsString::from).to_vec()
            }
            (
                None,
                Start::Own {
                    file,
                    program: true,
                },
            ) => vec![file.clone().into_os_string()],
            (
                None,
                Start::Own {
                    file,
                    program: false,
                },
            ) => vec![OsString::from("/bin/sh"), file.clone().into_os_string()],
        }
    }
}

/// The desktop that the person chose at a sign-in screen, else the account's own X session, else
/// an installed X11 desktop, the light ones first. `desktops` are the names and contents of the
/// session files of the installed X11 desktops.
fn choose(
    chosen: Option<&str>,
    own: Option<&Path>,
    desktops: &[(String, String)],
) -> Option<Start> {
    let sessions: Vec<Start> = desktops
        .iter()
        .filter_map(|(name, file)| Start::of_file(name, file))
        .collect();
    if let Some(start) = chosen.and_then(|chosen| {
        sessions
            .iter()
            .find(|start| matches!(start, Start::Session { name, .. } if name == chosen))
    }) {
        return Some(start.clone());
    }
    if let Some(own) = own
        && let Ok(file) = std::fs::metadata(own)
        && file.is_file()
        && file.len() > 0
    {
        return Some(Start::Own {
            file: own.to_owned(),
            program: file.permissions().mode() & 0o111 != 0,
        });
    }
    sessions
        .iter()
        .find(|start| !start.heavy())
        .or_else(|| sessions.first())
        .cloned()
}

/// An installed desktop that runs on a virtual screen. It ends when this is dropped, and also when
/// the host ends in any other way.
struct VirtualScreen {
    desktop: Desktop,
    /// The systemd service that runs the desktop, whose log says how it went.
    unit: String,
    /// Keeps the virtual screen while it is open.
    _lifeline: ChildStdin,
    script: Child,
}

impl VirtualScreen {
    async fn start(installed: &InstalledDesktop) -> io::Result<Self> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("the account has no runtime folder"))?;
        for number in (FIRST_NUMBER..).filter(|number| free(*number)).take(4) {
            let mut random = [0_u8; 24];
            getrandom::fill(&mut random)?;
            let (cookie, name) = random.split_at(16);
            let mut runtime = String::from("kodosi-screen-");
            for byte in name {
                write!(runtime, "{byte:02x}").map_err(io::Error::other)?;
            }
            let runtime = folder.join(runtime);
            DirBuilder::new().mode(0o700).create(&runtime)?;
            let authority = runtime.join("xauth");
            if let Err(error) = write_authority(&authority, number, cookie) {
                drop(std::fs::remove_dir_all(&runtime));
                return Err(error);
            }
            let mut desktop = Desktop::of_virtual_screen(number, &authority, installed.names());
            let mut script = Command::new("/bin/sh");
            script
                .args(["-c", VIRTUAL_SCREEN_SCRIPT, "sh"])
                .arg(&installed.server)
                .arg(format!(":{number}"))
                .arg(&runtime)
                .arg(installed.session().unwrap_or_default())
                .args(installed.command());
            desktop.enter(&mut script);
            let mut script = match script
                .env(VIRTUAL_SCREEN, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(script) => script,
                Err(error) => {
                    drop(std::fs::remove_dir_all(&runtime));
                    return Err(error);
                }
            };
            let unit = format!("kodosi-screen-{}.service", script.id().unwrap_or_default());
            let (Some(lifeline), Some(said)) = (script.stdin.take(), script.stdout.take()) else {
                return Err(io::Error::other("the virtual screen has no pipes"));
            };
            let mut line = String::new();
            tokio::time::timeout(SERVER_START, BufReader::new(said).read_line(&mut line))
                .await
                .map_err(|_| {
                    io::Error::other("the X server of the virtual screen did not answer")
                })??;
            if line == "ready\n" {
                let places = Places::computer();
                desktop.x11 = Some(
                    x_server(&places.sockets, number)
                        .filter(|server| {
                            server.uid == rustix::process::getuid()
                                && marked(&places.processes, server.pid)
                        })
                        .ok_or_else(|| {
                            io::Error::other("another X server took the virtual screen's display")
                        })?,
                );
                return Ok(Self {
                    desktop,
                    unit,
                    _lifeline: lifeline,
                    script,
                });
            }
        }
        Err(io::Error::other(
            "no X server of a virtual screen started; Xvfb run by hand says why",
        ))
    }

    /// Waits until the desktop ends, as when the person logs out of it.
    async fn ended(&mut self) {
        drop(self.script.wait().await);
    }
}

/// A virtual screen that outlives the helpers that show it, so that its apps stay open while a
/// helper starts again. It ends some minutes after the last helper quit, when its desktop ends, or
/// once dropped.
pub(crate) struct Kept {
    desktop: Desktop,
    /// How many helpers show it.
    shown: watch::Sender<usize>,
    ended: watch::Receiver<bool>,
    task: JoinHandle<()>,
}

impl Kept {
    /// Starts the desktop on a virtual screen; `problem` hears when the desktop ends by itself.
    pub(crate) async fn start(
        installed: &InstalledDesktop,
        problem: Arc<dyn Fn(&str) + Send + Sync>,
    ) -> io::Result<Self> {
        let screen = VirtualScreen::start(installed).await?;
        let desktop = screen.desktop.clone();
        let (shown, showing) = watch::channel(0);
        let (ending, ended) = watch::channel(false);
        let task = tokio::spawn(keep(screen, showing, ending, problem));
        Ok(Self {
            desktop,
            shown,
            ended,
            task,
        })
    }

    pub(crate) const fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    pub(crate) fn runs(&self) -> bool {
        !*self.ended.borrow()
    }

    /// Keeps the screen while the helper that holds the result shows it.
    pub(crate) fn show(&self) -> Showing {
        self.shown.send_modify(|count| *count += 1);
        Showing {
            shown: self.shown.clone(),
            ended: self.ended.clone(),
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A helper's hold on the virtual screen that it shows.
pub(crate) struct Showing {
    shown: watch::Sender<usize>,
    ended: watch::Receiver<bool>,
}

impl Showing {
    /// Waits until the desktop ends, as when the person logs out of it, or the screen ends.
    pub(crate) async fn ended(&mut self) {
        drop(self.ended.wait_for(|ended| *ended).await);
    }
}

impl Drop for Showing {
    fn drop(&mut self) {
        self.shown
            .send_modify(|count| *count = count.saturating_sub(1));
    }
}

async fn keep(
    mut screen: VirtualScreen,
    mut shown: watch::Receiver<usize>,
    ending: watch::Sender<bool>,
    problem: Arc<dyn Fn(&str) + Send + Sync>,
) {
    tokio::select! {
        () = screen.ended() => problem(&format!(
            "the desktop on the virtual screen ended; journalctl --user --unit {} has its log",
            screen.unit
        )),
        () = unshown(&mut shown) => {}
    }
    drop(screen);
    ending.send_replace(true);
}

/// Returns once no helper showed the screen for a while.
async fn unshown(shown: &mut watch::Receiver<usize>) {
    loop {
        if shown.wait_for(|count| *count == 0).await.is_err() {
            return;
        }
        tokio::select! {
            () = tokio::time::sleep(STAYS) => return,
            _ = shown.wait_for(|count| *count > 0) => {}
        }
    }
}

/// Whether no X server takes display `number`, also one that holds only its abstract socket, as
/// one with other folders does.
fn free(number: u32) -> bool {
    let socket = format!("{X11_SOCKETS}/X{number}");
    !Path::new(&format!("/tmp/.X{number}-lock")).exists()
        && !Path::new(&socket).exists()
        && SocketAddrUnix::new_abstract_name(socket.as_bytes())
            .is_ok_and(|name| reach(&name).is_err_and(|error| error != Errno::AGAIN))
}

/// Writes the cookie that lets the account's programs, and no one else, use display `number`.
fn write_authority(path: &Path, number: u32, cookie: &[u8]) -> io::Result<()> {
    let number = number.to_string();
    let mut entry = 0xffff_u16.to_be_bytes().to_vec();
    for field in [&b""[..], number.as_bytes(), b"MIT-MAGIC-COOKIE-1", cookie] {
        entry.extend_from_slice(
            &u16::try_from(field.len())
                .map_err(io::Error::other)?
                .to_be_bytes(),
        );
        entry.extend_from_slice(field);
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(&entry)
}

fn installed(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return Path::new(program).is_file().then(|| PathBuf::from(program));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|folder| folder.join(program))
        .find(|path| executable(path))
}

fn executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

/// The names and contents of the session files of the installed X11 desktops, in the order of
/// their names. A file in a folder that comes first in `XDG_DATA_DIRS` hides the file of the same
/// name in a later folder.
fn x11_desktops() -> Vec<(String, String)> {
    let folders = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|folders| !folders.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let mut desktops = BTreeMap::new();
    for file in folders
        .split(':')
        .filter_map(|folder| std::fs::read_dir(Path::new(folder).join("xsessions")).ok())
        .flat_map(Iterator::flatten)
    {
        if let Ok(name) = file.file_name().into_string()
            && let Some(name) = name.strip_suffix(".desktop")
            && !desktops.contains_key(name)
            && let Ok(contents) = std::fs::read_to_string(file.path())
        {
            desktops.insert(name.to_owned(), contents);
        }
    }
    desktops.into_iter().collect()
}

/// The keys of a group of a desktop entry file, such as `[Desktop Entry]`.
fn group<'a>(file: &'a str, name: &str) -> HashMap<&'a str, &'a str> {
    let header = format!("[{name}]");
    file.lines()
        .skip_while(|line| line.trim() != header)
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            Some((key.trim(), value.trim()))
        })
        .collect()
}

/// The variables of `VARIABLES` in a program's environment as `/proc` gives it.
fn variables_of(environment: &[u8]) -> BTreeMap<&'static str, OsString> {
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
    use std::{
        fs::Permissions,
        io::{BufRead as _, BufReader},
        os::unix::{fs::PermissionsExt, net::UnixListener},
        path::{Path, PathBuf},
        process::Stdio,
        time::{Duration, Instant},
    };

    use rustix::{
        net::UCred,
        process::{Gid, Pid, Signal, Uid},
    };

    use super::{
        Desktop, Places, Start, VIRTUAL_SCREEN, VIRTUAL_SCREEN_SCRIPT, choose, local_display,
        of_account, variables_of,
    };

    fn places(folder: &Path) -> Places {
        let places = Places {
            sockets: folder.join("sockets"),
            sessions: folder.join("sessions"),
            processes: folder.join("processes"),
        };
        for made in [&places.sockets, &places.sessions, &places.processes] {
            std::fs::create_dir(made).unwrap();
        }
        places
    }

    /// Process `pid` in `places` with `file`, such as its `environ`, holding `contents`.
    fn process(places: &Places, pid: i32, file: &str, contents: &str) -> Pid {
        let folder = places.processes.join(pid.to_string());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file), contents).unwrap();
        Pid::from_raw(pid).unwrap()
    }

    #[test]
    fn only_a_display_of_this_computer_can_be_its_desktop() {
        assert_eq!(local_display(":0"), Some(0));
        assert_eq!(local_display(":1.0"), Some(1));
        assert_eq!(local_display("unix:10"), Some(10));
        assert_eq!(local_display("localhost:10.0"), None);
        assert_eq!(local_display("studio:0"), None);
        assert_eq!(local_display(""), None);
    }

    #[test]
    fn only_a_program_in_a_desktop_brings_its_display() {
        let folder = tempfile::tempdir().unwrap();
        let places = places(folder.path());
        let _server = UnixListener::bind(places.sockets.join("X7")).unwrap();
        let desktop = "HOME=/home/someone\0XDG_CURRENT_DESKTOP=XFCE\0DISPLAY=:7\0XAUTHORITY=/home/someone/.Xauthority\0";
        let found = Desktop::of(variables_of(desktop.as_bytes()), true, &places).unwrap();
        assert!(found.on_x11());
        assert!(
            found
                .variables
                .contains(&("XAUTHORITY", "/home/someone/.Xauthority".into()))
        );
        let tests = "HOME=/home/someone\0DISPLAY=:7\0";
        assert_eq!(
            Desktop::of(variables_of(tests.as_bytes()), true, &places),
            None,
            "a virtual display without a desktop, as a server's"
        );
    }

    #[test]
    fn only_an_x_server_of_the_account_shows_its_display() {
        let folder = tempfile::tempdir().unwrap();
        let places = places(folder.path());
        let (own, stranger) = (Uid::from_raw(4242), Uid::from_raw(4343));
        let server = |uid, pid| UCred {
            pid,
            uid,
            gid: Gid::ROOT,
        };
        let plain = process(&places, 10, "environ", "HOME=/home/someone\0");
        assert!(of_account(&server(own, plain), own, 0, &places));
        assert!(
            !of_account(&server(stranger, plain), own, 0, &places),
            "another account's server, which may let anyone in"
        );
        let marked = process(&places, 11, "environ", &format!("{VIRTUAL_SCREEN}=1\0"));
        assert!(
            !of_account(&server(own, marked), own, 100, &places),
            "a virtual screen of Kodosi's, whose display its desktop hands on to the account's services"
        );

        let manager = process(
            &places,
            12,
            "cgroup",
            "0::/system.slice/display-manager.service\n",
        );
        let root = server(Uid::ROOT, manager);
        std::fs::write(
            places.sessions.join("3"),
            "UID=4343\nUSER=stranger\nSTATE=active\nDISPLAY=:0\n",
        )
        .unwrap();
        assert!(
            !of_account(&root, own, 0, &places),
            "root's server for another account's sign-in"
        );
        std::fs::write(
            places.sessions.join("4"),
            "UID=4242\nUSER=someone\nSTATE=active\nDISPLAY=:0\n",
        )
        .unwrap();
        assert!(
            of_account(&root, own, 0, &places),
            "root's server for the account, as display managers run it"
        );
        assert!(!of_account(&root, own, 1, &places));

        let started = process(
            &places,
            13,
            "cgroup",
            "1:name=systemd:/user.slice/user-4242.slice/session-2.scope\n0::/user.slice/user-4242.slice/session-2.scope\n",
        );
        assert!(
            of_account(&server(Uid::ROOT, started), own, 1, &places),
            "root's server that startx started in a login session of the account"
        );
        assert!(
            !of_account(&server(Uid::ROOT, started), stranger, 1, &places),
            "root's server that another account's startx started"
        );
        let service = process(
            &places,
            14,
            "cgroup",
            "0::/user.slice/user-4242.slice/user@4242.service/app.slice/x.service\n",
        );
        assert!(
            !of_account(&server(Uid::ROOT, service), own, 1, &places),
            "root's server outside a login session"
        );
    }

    #[test]
    fn a_wayland_desktop_counts_while_its_compositor_answers_and_never_as_x11() {
        let folder = tempfile::tempdir().unwrap();
        let places = places(folder.path());
        let _x11_programs = UnixListener::bind(places.sockets.join("X7")).unwrap();
        let session = format!(
            "XDG_CURRENT_DESKTOP=KDE\0XDG_RUNTIME_DIR={}\0WAYLAND_DISPLAY=wayland-0\0DISPLAY=:7\0",
            folder.path().display()
        );
        assert_eq!(
            Desktop::of(variables_of(session.as_bytes()), true, &places),
            None,
            "the X server that the desktop runs for X11 programs, which shows none of the others"
        );
        let _compositor = UnixListener::bind(folder.path().join("wayland-0")).unwrap();
        let desktop = Desktop::of(variables_of(session.as_bytes()), true, &places).unwrap();
        assert!(!desktop.on_x11());
    }

    #[test]
    fn the_persons_choice_starts_first_then_their_own_x_session_then_a_light_desktop() {
        let folder = tempfile::tempdir().unwrap();
        let own = folder.path().join(".xsession");
        let desktops = [
            (
                "default",
                "[Desktop Entry]\nName=Default Xsession\nExec=default\n",
            ),
            (
                "gnome-xorg",
                "[Desktop Entry]\nName=GNOME on Xorg\nExec=gnome-session\nDesktopNames=GNOME\n",
            ),
            (
                "xfce",
                "[Desktop Entry]\nName=Xfce Session\nExec=startxfce4\nDesktopNames=XFCE\n",
            ),
        ]
        .map(|(name, file)| (name.to_owned(), file.to_owned()));
        let xfce = Start::Session {
            name: "xfce".to_owned(),
            exec: "startxfce4".to_owned(),
            names: Some("XFCE".to_owned()),
        };
        assert_eq!(choose(None, Some(&own), &desktops), Some(xfce));
        assert!(
            matches!(choose(Some("gnome-xorg"), Some(&own), &desktops),
                Some(Start::Session { name, .. }) if name == "gnome-xorg"),
            "the desktop that the person chose at a sign-in screen"
        );
        std::fs::write(&own, "exec startxfce4\n").unwrap();
        assert_eq!(
            choose(None, Some(&own), &desktops),
            Some(Start::Own {
                file: own.clone(),
                program: false
            }),
            "an X session file that is not a program, as many guides make it"
        );
        assert_eq!(
            choose(None, None, &desktops[..1]),
            None,
            "a server without a desktop, also with a sign-in screen's default entry"
        );
    }

    fn stand_in(folder: &Path, name: &str, script: &str) -> PathBuf {
        let path = folder.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
        std::fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// The process whose id a stand-in wrote to `file`, once it did.
    fn written(file: &Path) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(id) = std::fs::read_to_string(file)
                && let Some(id) = id.strip_suffix('\n')
            {
                return id.parse().unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "{} was not written",
                file.display()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Whether process `id` ended, also when nobody collected it yet.
    fn ends(id: u32) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let state = std::fs::read_to_string(format!("/proc/{id}/stat")).ok();
            if state.is_none_or(|state| {
                state
                    .rsplit(')')
                    .next()
                    .and_then(|rest| rest.split_whitespace().next())
                    == Some("Z")
            }) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Ending {
        LogOut,
        HostGoes,
        ServiceStops,
    }

    /// Kodosi's script with stand-ins: an X server that is ready at once, perhaps before the
    /// script waits for it, and a systemd service of the desktop that logs out at once, or stays
    /// until the host goes or the host's service stops.
    #[test]
    fn a_virtual_screen_ends_its_desktop_and_its_x_server_and_leaves_nothing_behind() {
        for ending in [Ending::LogOut, Ending::HostGoes, Ending::ServiceStops] {
            let folder = tempfile::tempdir().unwrap();
            let folder = folder.path();
            let xvfb = stand_in(
                folder,
                "Xvfb",
                "echo $$ >\"$0.pid\"\nkill -USR1 \"$PPID\"\nexec sleep 30\n",
            );
            stand_in(
                folder,
                "systemd-run",
                if ending == Ending::LogOut {
                    "exit 0\n"
                } else {
                    "echo $$ >\"$0.pid\"\nexec sleep 30\n"
                },
            );
            stand_in(
                folder,
                "systemctl",
                "kill \"$(cat \"${0%/*}/systemd-run.pid\")\"\n",
            );
            let runtime = folder.join("runtime");
            std::fs::create_dir(&runtime).unwrap();
            std::fs::write(runtime.join("xauth"), b"").unwrap();
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![folder.to_owned()];
            paths.extend(std::env::split_paths(&path));
            let mut script = std::process::Command::new("/bin/sh")
                .args(["-c", VIRTUAL_SCREEN_SCRIPT, "sh"])
                .arg(&xvfb)
                .arg(":7")
                .arg(&runtime)
                .arg("xfce")
                .arg("startxfce4")
                .env("PATH", std::env::join_paths(paths).unwrap())
                .env("HOME", folder)
                .env("XDG_RUNTIME_DIR", folder)
                .env("DISPLAY", ":7")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let lifeline = script.stdin.take();
            let mut said = String::new();
            BufReader::new(script.stdout.take().unwrap())
                .read_line(&mut said)
                .unwrap();
            assert_eq!(said, "ready\n", "{ending:?}");
            let server = written(&folder.join("Xvfb.pid"));
            let desktop =
                (ending != Ending::LogOut).then(|| written(&folder.join("systemd-run.pid")));
            match ending {
                Ending::LogOut => {}
                Ending::HostGoes => drop(lifeline),
                Ending::ServiceStops => rustix::process::kill_process(
                    Pid::from_raw(i32::try_from(script.id()).unwrap()).unwrap(),
                    Signal::TERM,
                )
                .unwrap(),
            }
            script.wait().unwrap();
            assert!(ends(server), "the X server, {ending:?}");
            assert!(desktop.is_none_or(ends), "the desktop, {ending:?}");
            assert!(!runtime.exists(), "the runtime folder, {ending:?}");
        }
    }
}
