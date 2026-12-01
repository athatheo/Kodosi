//! The screen of the Linux account that runs Kodosi: the account's own display, else its installed
//! desktop on a virtual screen that Kodosi starts. A server has neither. How Kodosi started, by the
//! app or in an SSH login, does not matter.

use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    fmt::Write as _,
    fs::DirBuilder,
    io::{self, Write as _},
    os::unix::{
        ffi::OsStringExt,
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use tokio::{
    io::{AsyncBufReadExt as _, BufReader},
    process::{Child, ChildStdin, Command},
};

/// What a program needs to reach a desktop.
const VARIABLES: [&str; 6] = [
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
];

/// Marks the X server of a virtual screen that Kodosi started, which is never a display of the
/// account. The desktop on it does not get the mark: desktops hand their environment on to the
/// services of the account, and the mark would then reach the services of a real display.
const VIRTUAL_SCREEN: &str = "KODOSI_VIRTUAL_SCREEN";

/// The first display number of a virtual screen, above the ones of sign-in screens, xrdp and VNC.
const FIRST_NUMBER: u32 = 100;

/// How long the X server of a virtual screen has to answer.
const SERVER_START: Duration = Duration::from_secs(10);

/// Runs a desktop on a virtual screen, with a runtime folder that holds the cookie of its X server.
/// It starts the X server and says `ready` once the server answers. Through the account's user bus,
/// it runs the desktop as a systemd service of the account, with a message bus of its own and that
/// runtime folder: the desktop gets the account's environment from systemd, without the identity of
/// another session, and what it starts at runtime, such as agents, mounts and the settings that it
/// hands on, stays inside the virtual screen. When the desktop ends, or the standard input of the
/// script closes, as when the host ends in any way, systemd ends every program of the desktop. Then
/// the script ends the X server, unmounts what the desktop mounted in the runtime folder, and
/// removes the folder.
const VIRTUAL_SCREEN_SCRIPT: &str = r#"
xvfb=$1 display=$2 runtime=$3
shift 3
authority=$runtime/xauth
exec 3<&0 4>&1 </dev/null >/dev/null 2>&1
trap : USR1
(trap '' USR1; exec "$xvfb" "$display" -screen 0 1920x1080x24 -nolisten tcp -noreset -auth "$authority" 3<&- 4>&-) &
server=$!
(read -r _ <&3; kill "$server") 4>&- &
watcher=$!
wait "$server"
trap '' USR1
kill "$watcher"
if kill -0 "$server"; then
  identity="WAYLAND_DISPLAY DESKTOP_SESSION XDG_MENU_PREFIX XDG_SEAT XDG_SEAT_PATH XDG_SESSION_CLASS XDG_SESSION_DESKTOP XDG_SESSION_ID XDG_SESSION_PATH XDG_VTNR"
  [ -n "${XDG_CURRENT_DESKTOP-}" ] || identity="$identity XDG_CURRENT_DESKTOP"
  export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
  unit=kodosi-screen-$$.service
  set -- dbus-run-session -- "$@"
  [ -z "${XDG_CURRENT_DESKTOP-}" ] || set -- --setenv=XDG_CURRENT_DESKTOP="$XDG_CURRENT_DESKTOP" "$@"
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
  kill "$watcher"
  systemctl --user stop "$unit"
  kill "$server"
  wait "$server"
fi
for mount in $(awk -v runtime="$runtime/" 'index($2, runtime) == 1 { print $2 }' /proc/self/mounts); do
  fusermount3 -u -z "$mount" || fusermount -u -z "$mount"
done
rm -rf "$runtime"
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

/// A desktop of the person that runs on this computer now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Desktop {
    x11: bool,
    variables: Vec<(&'static str, OsString)>,
}

impl Desktop {
    /// The desktop that this program runs in, else the desktop of another program of the same
    /// person.
    fn find() -> Option<Self> {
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
            .is_some_and(|number| crate::x_server_answers(number) && !virtual_screen(number))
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

    fn of_virtual_screen(number: u32, authority: &Path, names: Option<&OsString>) -> Self {
        let mut variables = vec![
            ("DISPLAY", OsString::from(format!(":{number}"))),
            ("XAUTHORITY", authority.as_os_str().to_owned()),
            ("XDG_SESSION_TYPE", OsString::from("x11")),
        ];
        variables.extend(names.map(|names| ("XDG_CURRENT_DESKTOP", names.clone())));
        variables
            .extend(std::env::var_os("XDG_RUNTIME_DIR").map(|folder| ("XDG_RUNTIME_DIR", folder)));
        Self {
            x11: true,
            variables,
        }
    }
}

/// An installed desktop of the account, which Kodosi can start on a virtual screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledDesktop {
    program: OsString,
    arguments: Vec<OsString>,
    /// The names of the desktop, such as `XFCE`. The account's own X session sets them itself.
    names: Option<OsString>,
    /// Xvfb, the X server of a virtual screen.
    server: PathBuf,
}

impl InstalledDesktop {
    /// The account's own X session, else the first installed X11 desktop, while Xvfb is installed
    /// and the account's systemd user manager runs: only systemd ends every program of a desktop.
    /// Desktops that run only on Wayland do not start on a virtual screen.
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
        let own = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".xsession"));
        Self::choose(own.as_deref(), &x11_desktops(), server)
    }

    /// `own` is the account's X session file, which runs as a shell script when it is not a
    /// program, as on Debian. `desktops` are the session files of the installed X11 desktops.
    fn choose(own: Option<&Path>, desktops: &[String], server: PathBuf) -> Option<Self> {
        if let Some((own, file)) = own.and_then(|own| Some((own, std::fs::metadata(own).ok()?)))
            && file.is_file()
            && file.len() > 0
        {
            let (program, arguments) = if file.permissions().mode() & 0o111 == 0 {
                (OsString::from("/bin/sh"), vec![own.as_os_str().to_owned()])
            } else {
                (own.as_os_str().to_owned(), Vec::new())
            };
            return Some(Self {
                program,
                arguments,
                names: None,
                server,
            });
        }
        desktops.iter().find_map(|file| {
            let entry = desktop_entry(file);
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
            Some(Self {
                program: OsString::from("/bin/sh"),
                arguments: vec![OsString::from("-c"), OsString::from(*exec)],
                names: entry
                    .get("DesktopNames")
                    .map(|names| OsString::from(names.trim_end_matches(';').replace(';', ":"))),
                server: server.clone(),
            })
        })
    }
}

/// An installed desktop that runs on a virtual screen. It ends when this is dropped, and also when
/// the host ends in any other way.
pub(crate) struct VirtualScreen {
    desktop: Desktop,
    /// Keeps the virtual screen while it is open.
    _lifeline: ChildStdin,
    script: Child,
}

impl VirtualScreen {
    pub(crate) async fn start(installed: &InstalledDesktop) -> io::Result<Self> {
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
            let desktop = Desktop::of_virtual_screen(number, &authority, installed.names.as_ref());
            let mut script = Command::new("/bin/sh");
            script
                .args(["-c", VIRTUAL_SCREEN_SCRIPT, "sh"])
                .arg(&installed.server)
                .arg(format!(":{number}"))
                .arg(&runtime)
                .arg(&installed.program)
                .args(&installed.arguments);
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
                return Ok(Self {
                    desktop,
                    _lifeline: lifeline,
                    script,
                });
            }
        }
        Err(io::Error::other("no virtual screen started"))
    }

    pub(crate) const fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// Waits until the desktop ends, as when the person logs out of it.
    pub(crate) async fn ended(&mut self) {
        drop(self.script.wait().await);
    }
}

/// Whether Kodosi started the X server of display `number` for a virtual screen.
fn virtual_screen(number: u32) -> bool {
    std::fs::read_to_string(format!("/tmp/.X{number}-lock"))
        .ok()
        .and_then(|lock| lock.trim().parse::<u32>().ok())
        .and_then(|server| std::fs::read(format!("/proc/{server}/environ")).ok())
        .is_some_and(|environment| {
            environment.split(|byte| *byte == 0).any(|entry| {
                entry
                    .strip_prefix(VIRTUAL_SCREEN.as_bytes())
                    .is_some_and(|value| value.starts_with(b"="))
            })
        })
}

/// Whether no X server takes display `number`.
fn free(number: u32) -> bool {
    !Path::new(&format!("/tmp/.X{number}-lock")).exists()
        && !Path::new(&format!("/tmp/.X11-unix/X{number}")).exists()
        && !crate::x_server_answers(number)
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
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?
        .write_all(&entry)
}

/// The path of an installed program, from `PATH`.
fn installed(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return Path::new(program).is_file().then(|| PathBuf::from(program));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|folder| folder.join(program))
        .find(|path| {
            std::fs::metadata(path)
                .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
        })
}

/// The session files of the installed X11 desktops, in the order of their file names. A file in a
/// folder that comes first in `XDG_DATA_DIRS` hides the file of the same name in a later folder.
fn x11_desktops() -> Vec<String> {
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
            && name.ends_with(".desktop")
            && !desktops.contains_key(&name)
            && let Ok(contents) = std::fs::read_to_string(file.path())
        {
            desktops.insert(name, contents);
        }
    }
    desktops.into_values().collect()
}

/// The keys of a session file's `[Desktop Entry]` group.
fn desktop_entry(file: &str) -> HashMap<&str, &str> {
    file.lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            Some((key.trim(), value.trim()))
        })
        .collect()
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
    use std::{
        ffi::OsString,
        fs::Permissions,
        io::{BufRead as _, BufReader},
        os::{
            linux::net::SocketAddrExt,
            unix::{
                fs::PermissionsExt,
                net::{SocketAddr, UnixListener},
            },
        },
        path::PathBuf,
        process::Stdio,
    };

    use super::{Desktop, InstalledDesktop, VIRTUAL_SCREEN, variables_of};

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
        let found = Desktop::of(variables_of(desktop.as_bytes()), true).unwrap();
        assert!(found.on_x11());
        assert!(
            found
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
    fn a_virtual_screen_of_kodosi_is_no_display_of_the_account() {
        let number = 57_000 + std::process::id() % 4_000;
        let _server = x_server(number);
        let program = format!("XDG_CURRENT_DESKTOP=XFCE\0DISPLAY=:{number}\0");
        assert!(Desktop::of(variables_of(program.as_bytes()), true).is_some());
        let mut server = std::process::Command::new("sh")
            .args(["-c", "echo; read -r _"])
            .env(VIRTUAL_SCREEN, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut String::new())
            .unwrap();
        let lock = PathBuf::from(format!("/tmp/.X{number}-lock"));
        std::fs::write(&lock, format!("{:>10}\n", server.id())).unwrap();
        let found = Desktop::of(variables_of(program.as_bytes()), true);
        drop(std::fs::remove_file(&lock));
        drop(server.stdin.take());
        drop(server.wait());
        assert_eq!(
            found, None,
            "a service that the desktop on the virtual screen handed its display to"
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

    #[test]
    fn the_accounts_own_x_session_starts_first_then_an_installed_x11_desktop() {
        let folder = tempfile::tempdir().unwrap();
        let own = folder.path().join(".xsession");
        let server = PathBuf::from("/usr/bin/Xvfb");
        let desktops = [
            "[Desktop Entry]\nName=Default Xsession\nExec=default\n".to_owned(),
            "[Desktop Entry]\nName=Xfce Session\nExec=startxfce4\nDesktopNames=XFCE\n".to_owned(),
        ];
        let started = InstalledDesktop::choose(Some(&own), &desktops, server.clone()).unwrap();
        assert_eq!(started.arguments, ["-c", "startxfce4"].map(OsString::from));
        assert_eq!(started.names, Some(OsString::from("XFCE")));
        std::fs::write(&own, "exec startxfce4\n").unwrap();
        let started = InstalledDesktop::choose(Some(&own), &desktops, server.clone()).unwrap();
        assert_eq!(
            (started.program, started.arguments),
            (
                OsString::from("/bin/sh"),
                vec![own.clone().into_os_string()]
            ),
            "an X session file that is not a program, as many guides make it"
        );
        std::fs::set_permissions(&own, Permissions::from_mode(0o755)).unwrap();
        let started = InstalledDesktop::choose(Some(&own), &desktops, server.clone()).unwrap();
        assert_eq!(started.program, own.into_os_string());
        assert_eq!(
            InstalledDesktop::choose(None, &desktops[..1], server),
            None,
            "a server without a desktop, also with a sign-in screen's default entry"
        );
    }
}
