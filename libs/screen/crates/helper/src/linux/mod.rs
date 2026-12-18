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
    crate::common::run(async move {
        if let Some(server) = arguments.x11 {
            x11::serve(arguments.token, server, arguments.virtual_screen).await;
        } else {
            tokio::task::LocalSet::new()
                .run_until(session::serve(arguments))
                .await;
        }
    });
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
}
