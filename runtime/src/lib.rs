//! The engine of Kodosi. One build is a computer (`host`), which runs sessions and agents, the
//! other a phone (`phone`).

#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "ios", target_arch = "aarch64"),
    all(target_os = "android", target_arch = "aarch64"),
    all(
        target_os = "windows",
        target_env = "msvc",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
compile_error!(
    "Kodosi supports arm64 macOS, x86_64 Linux GNU, x86_64 or arm64 Windows MSVC, and arm64 iOS and Android"
);

#[cfg(not(any(feature = "host", feature = "phone")))]
compile_error!("Build the runtime for a computer (host) or for a phone (phone)");
#[cfg(all(feature = "host", feature = "phone"))]
compile_error!("A computer hosts sessions, and a phone has the talk: build one of the two");
#[cfg(all(any(target_os = "ios", target_os = "android"), feature = "host"))]
compile_error!(
    "Phones view sessions hosted elsewhere: build with --no-default-features --features phone"
);

#[macro_use]
pub mod text;
pub mod agents;
pub mod canvas;
pub mod chat;
mod check;
#[cfg(feature = "host")]
pub mod cli;
mod clock;
#[cfg(feature = "host")]
mod code;
mod config;
mod deeds;
pub mod desktop;
pub mod diagnostics;
pub mod dosi;
mod error;
pub mod files;
#[cfg(feature = "host")]
mod folders;
#[cfg(feature = "host")]
mod git;
mod hex;
pub(crate) mod identity;
mod ids;
pub mod limits;
pub mod links;
#[cfg(feature = "host")]
pub mod local_host;
mod names;
pub(crate) mod network;
mod notes;
mod paths;
pub mod pipe;
pub(crate) mod projects;
pub mod prose;
pub mod protocol;
pub mod provider;
mod runtime;
mod saver;
pub mod shared_screen;
#[cfg(feature = "host")]
mod skills;
pub mod speech;
#[cfg(feature = "host")]
pub mod stage;
mod steps;
#[cfg(feature = "phone")]
pub mod talk;
pub mod terminal;
pub mod video;
mod wake;
mod web;
mod worktree;

pub use config::{Config, HostKind};
pub use error::{Error, Result};
pub use protocol::{Command, CommandEnvelope, Event, EventBody};
pub use runtime::{Direct, RuntimeHandle, WAITING_COMMANDS, start};
#[cfg(feature = "phone")]
pub use runtime::{TalkInput, TalkLine};

pub const PRODUCT_VERSION: &str = env!("KODOSI_VERSION");
