mod away;
mod capture;
mod clipboard;
mod frames;
mod hand;
mod input;
mod keymap;
mod keys;
mod notice;
mod portal;
mod session;
mod x11;

use std::{ffi::OsString, path::PathBuf, time::Duration};

const FIRST_LOOK: Duration = Duration::from_secs(3);
const CALL_LIMIT: Duration = Duration::from_secs(10);

async fn connect(bus: zbus::connection::Builder<'_>) -> Option<zbus::Connection> {
    tokio::time::timeout(FIRST_LOOK, bus.method_timeout(CALL_LIMIT).build())
        .await
        .ok()?
        .ok()
}

pub(crate) fn run() {
    let Some(arguments) = Arguments::read(std::env::args_os().skip(1)) else {
        return;
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    if let Some(server) = arguments.x11 {
        runtime.block_on(x11::serve(
            arguments.token,
            server,
            arguments.virtual_screen,
        ));
    } else {
        tokio::task::LocalSet::new().block_on(&runtime, session::serve(arguments));
    }
    // A thread blocked reading the host's link would otherwise keep the helper from exiting.
    runtime.shutdown_timeout(Duration::ZERO);
}

struct Arguments {
    token: String,
    grant: PathBuf,
    x11: Option<x11::Server>,
    virtual_screen: bool,
}

impl Arguments {
    fn read(mut arguments: impl Iterator<Item = OsString>) -> Option<Self> {
        let (mut token, mut grant, mut x11, mut virtual_screen) = (None, None, None, false);
        while let Some(argument) = arguments.next() {
            if argument == "--token" {
                token = arguments.next().and_then(|token| token.into_string().ok());
            } else if argument == "--grant" {
                grant = arguments.next().map(PathBuf::from);
            } else if argument == "--x11" {
                x11 = arguments
                    .next()
                    .and_then(|server| x11::Server::parse(server.to_str()?));
            } else if argument == "--virtual" {
                virtual_screen = true;
            }
        }
        Some(Self {
            token: token?,
            grant: grant?,
            x11,
            virtual_screen,
        })
    }
}

pub(super) trait Told: Send + 'static {
    fn stopped() -> Self;
    fn changed() -> Self;
    fn failed(generation: u64, problem: String) -> Self;
    fn redraw() -> Self;
}
