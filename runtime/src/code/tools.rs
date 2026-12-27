//! Optional, versioned navigation tools live beside app data. Never install into a checkout.
use kodosi_os::process::{find_executables_in, spawn_helper};
use serde_json::{Value, json};
use std::{path::PathBuf, process::Stdio};
use tokio::process::Command;

const LOCK: &str = include_str!("tools/package-lock.json");
const MANIFEST: &str = include_str!("tools/package.json");
const CLI: &str = "node_modules/typescript-language-server/lib/cli.mjs";

fn managed() -> Option<PathBuf> {
    let root = std::env::var_os("KODOSI_CODE_TOOLS")?;
    Some(PathBuf::from(root).join(&crate::hex::sha256_hex(LOCK.as_bytes())[..16]))
}

fn executable(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    find_executables_in(name, &path).find(|file| file.is_absolute())
}

pub(super) fn typescript() -> Option<(PathBuf, Vec<String>)> {
    if let Some(script) = managed()
        .map(|dir| dir.join(CLI))
        .filter(|file| file.is_file())
    {
        return Some((
            executable("node")?,
            vec![script.to_str()?.to_owned(), "--stdio".into()],
        ));
    }
    Some((
        executable("typescript-language-server")?,
        vec!["--stdio".into()],
    ))
}

pub(super) fn status() -> Result<Value, &'static str> {
    Ok(json!({"typescript":typescript().is_some()}))
}

pub(super) async fn install() -> Result<Value, &'static str> {
    let destination = managed().ok_or("unsupported")?;
    if destination.join(CLI).is_file() {
        return status();
    }
    let root = destination.parent().ok_or("install")?;
    let node = executable("node").ok_or("node")?;
    let npm = executable(if cfg!(windows) { "npm.cmd" } else { "npm" }).ok_or("node")?;
    kodosi_os::fs::create_private_dir(root).map_err(|_| "install")?;
    let temp = tempfile::Builder::new()
        .prefix("install-")
        .tempdir_in(root)
        .map_err(|_| "install")?;
    std::fs::write(temp.path().join("package.json"), MANIFEST).map_err(|_| "install")?;
    std::fs::write(temp.path().join("package-lock.json"), LOCK).map_err(|_| "install")?;
    let mut command = if cfg!(windows) {
        let mut command = Command::new(node);
        command.arg(
            npm.with_file_name("node_modules")
                .join("npm/bin/npm-cli.js"),
        );
        command
    } else {
        Command::new(npm)
    };
    let mut proc = spawn_helper(
        command
            .current_dir(temp.path())
            .args([
                "ci",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--engine-strict",
                "--fetch-retries=1",
                "--registry=https://registry.npmjs.org",
                "--replace-registry-host=never",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )
    .map_err(|_| "node")?;
    if !proc.wait().await.is_ok_and(|s| s.success()) || !temp.path().join(CLI).is_file() {
        return Err("install");
    }
    if std::fs::rename(temp.path(), &destination).is_err() && !destination.join(CLI).is_file() {
        return Err("install");
    }
    status()
}
