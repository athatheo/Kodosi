use std::{io, path::Path, process::Stdio, time::Duration};

use kodosi_os::{ipc, process::Identity};
use tokio::{io::AsyncReadExt as _, process::Command};

use super::{HELLO_TIMEOUT, role_endpoint};

pub(super) async fn belongs_to(root: &Path, pid: Option<u32>, role: &str) -> bool {
    let Some(peer) = pid.and_then(Identity::of) else {
        return false;
    };
    let Ok(mut program) = std::env::current_exe() else {
        return false;
    };
    if !cfg!(target_os = "macos") {
        let name = if role == "app" { "kodosi-qt" } else { "kodosi" };
        program.set_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    }
    if !peer.runs(&program) {
        return false;
    }
    let Ok(endpoint) = role_endpoint(root, role) else {
        return false;
    };
    matches!(tokio::time::timeout(HELLO_TIMEOUT, ipc::connect(&endpoint)).await,
        Ok(Ok(connection)) if connection.peer_pid() == pid && peer.live())
}

pub(crate) async fn connect(
    root: &Path,
    #[cfg(target_os = "linux")] login: &screen::WindowLogin,
) -> Option<(ipc::Stream, Identity)> {
    let pipe = ipc::connect(&role_endpoint(root, "desktop").ok()?)
        .await
        .ok()?;
    let app = Identity::of(pipe.peer_pid()?)?;
    if !belongs_to(root, Some(app.pid), "app").await || !app.live() {
        return None;
    }
    #[cfg(target_os = "linux")]
    let pipe = {
        use tokio::io::AsyncWriteExt as _;
        let mut pipe = pipe;
        let mut frame = Vec::new();
        ::desktop::write_frame(&mut frame, login, ::desktop::MAX_REQUEST).ok()?;
        pipe.write_all(&frame).await.ok()?;
        pipe
    };
    Some((pipe, app))
}

// The signed GUI, not a potentially older CLI-started host, is the responsible
// process for Accessibility. The worker has only private pipes and no listener.
pub(super) async fn serve(root: &Path, mut pipe: ipc::Stream) -> io::Result<()> {
    if !belongs_to(root, pipe.peer_pid(), "host").await {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(target_os = "linux")]
    let login: screen::WindowLogin = tokio::time::timeout(HELLO_TIMEOUT, async {
        let len = pipe.read_u32().await? as usize;
        if !(1..=::desktop::MAX_REQUEST).contains(&len) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut body = vec![0; len];
        pipe.read_exact(&mut body).await?;
        serde_json::from_slice(&body).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
    })
    .await??;
    let binary = std::env::current_exe()?;
    let mut folder = binary.parent().ok_or(io::ErrorKind::NotFound)?.to_owned();
    if cfg!(target_os = "macos") {
        folder = folder
            .parent()
            .ok_or(io::ErrorKind::NotFound)?
            .join("Helpers");
    }
    let helper = folder.join(format!("kodosi-desktop{}", std::env::consts::EXE_SUFFIX));
    let digest = if cfg!(target_os = "macos") {
        folder
            .parent()
            .ok_or(io::ErrorKind::NotFound)?
            .join("Resources/kodosi-desktop.sha256")
    } else {
        helper.with_extension("sha256")
    };
    let metadata = tokio::fs::symlink_metadata(&helper).await?;
    if !metadata.is_file()
        || metadata.len() > 256 * 1024 * 1024
        || tokio::fs::metadata(&digest).await?.len() > 66
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let checksum = async {
        let expected = tokio::fs::read_to_string(digest).await?;
        let mut file = tokio::fs::File::open(&helper).await?;
        let mut hash = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let n = file.read(&mut buffer).await?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
        }
        Ok::<_, io::Error>(crate::hex::hex(hash.finish().as_ref()) == expected.trim())
    };
    let signature = async {
        #[cfg(target_os = "macos")]
        return Ok::<_, io::Error>(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict"])
                .arg(&helper)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await?
                .success(),
        );
        #[cfg(not(target_os = "macos"))]
        Ok::<_, io::Error>(true)
    };
    let (matched, signed) = tokio::try_join!(checksum, signature)?;
    if !matched || !signed {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut first = [0; 4];
    tokio::time::timeout(HELLO_TIMEOUT, pipe.read_exact(&mut first)).await??;
    if !(1..=::desktop::MAX_REQUEST).contains(&(u32::from_be_bytes(first) as usize)) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let temp = tempfile::Builder::new().prefix("desktop-").tempdir()?;
    let mut command = Command::new(helper);
    command.env_clear().current_dir(temp.path());
    for name in [
        "PATH",
        "LANG",
        "SystemRoot",
        "WINDIR",
        "USERPROFILE",
        "USER",
        "LOGNAME",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for name in [
        "HOME",
        "TMPDIR",
        "TEMP",
        "TMP",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
    ] {
        command.env(name, temp.path());
    }
    #[cfg(target_os = "linux")]
    {
        if !login.enter(&mut command) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // With no desktop identity the SDK can mistake a GNOME login for a request to start Orca.
        if login.desktop.is_none() {
            command.env("CUA_DRIVER_RS_DISABLE_A11Y_ADVERTISE", "1");
        }
    }
    command
        .env("CUA_DRIVER_RS_TELEMETRY_ENABLED", "false")
        .env("CUA_TELEMETRY", "0")
        .env("CUA_DRIVER_RS_UPDATE_CHECK", "false")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command.spawn()?;
    let mut input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let mut output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (mut reader, mut writer) = pipe.into_split();
    let mut feed = (&first[..]).chain(&mut reader);
    tokio::select! {
        _ = tokio::io::copy(&mut feed, &mut input) => {},
        _ = tokio::io::copy(&mut output, &mut writer) => {},
    }
    drop(input);
    if tokio::time::timeout(Duration::from_secs(1), child.wait())
        .await
        .is_err()
    {
        child.kill().await?;
    }
    Ok(())
}
