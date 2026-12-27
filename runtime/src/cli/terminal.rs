//! `kodosi session attach`: a session in the terminal that the command runs in.

use std::{
    io::{self, IsTerminal, Read, Write},
    mem::DropGuard,
    path::Path,
    time::Duration,
};

use ghostty_vt::{Terminal, TerminalPolicy};
use kodosi_os::console::{self, RawMode, Resizes};
use tokio::{sync::mpsc, time::MissedTickBehavior};
use uuid::Uuid;

use crate::{
    Error, Result,
    local_host::{self, TerminalClient, TerminalFrame},
    protocol::ClientKind,
    terminal::Resize,
    text::Text,
};

const FIRST_SNAPSHOT: Duration = Duration::from_secs(5);
const DRAWING: Duration = Duration::from_millis(16);
const INPUT_WINDOW: usize = 16;
/// Control-] and then a full stop leave the session.
const ESCAPE: u8 = 0x1d;

pub(super) async fn attach(root: &Path, session: Uuid) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(Error::Invalid(
            "`kodosi session attach` needs an interactive terminal.".into(),
        ));
    }
    let TerminalClient {
        mut reader,
        mut writer,
        ..
    } = TerminalClient::connect(root, session, ClientKind::Command).await?;
    let first = tokio::time::timeout(FIRST_SNAPSHOT, local_host::read_terminal(&mut reader))
        .await
        .map_err(|_| Error::Other("terminal snapshot timed out".into()))??;
    let TerminalFrame::Checkpoint {
        bytes,
        console,
        next_sequence,
    } = first
    else {
        return Err(Error::Invalid(
            "terminal stream did not start with a snapshot".into(),
        ));
    };
    let mut mirror = Mirror::new(&bytes, console, next_sequence)?;
    let _own_screen = own_screen()?;
    mirror.draw()?;
    if let Ok((cols, rows)) = console::size() {
        local_host::write_resize(&mut writer, cols, rows).await?;
    }
    let mut typed = typed();
    let mut escaped = false;
    let mut unacknowledged = 0usize;
    let mut resizes = Resizes::new()?;
    let mut drawing = tokio::time::interval(DRAWING);
    drawing.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            bytes = typed.recv(), if unacknowledged < INPUT_WINDOW => {
                let Some(keys) = bytes.and_then(|bytes| keys(&bytes, &mut escaped)) else {
                    return Ok(());
                };
                if !keys.is_empty() {
                    local_host::write_input(&mut writer, &keys).await?;
                    unacknowledged += 1;
                }
            }
            frame = local_host::read_terminal(&mut reader) => match frame? {
                TerminalFrame::InputAck(ack) => {
                    unacknowledged = unacknowledged.saturating_sub(1);
                    if !ack.accepted && !ack.ended {
                        let refusal = || Text::plain("The terminal refused the input");
                        return Err(Error::Text(ack.message.unwrap_or_else(refusal)));
                    }
                }
                TerminalFrame::Checkpoint { bytes, console, next_sequence } => {
                    mirror = Mirror::new(&bytes, console, next_sequence)?;
                }
                TerminalFrame::Data { bytes, sequence } => mirror.write(&bytes, sequence)?,
                TerminalFrame::Resize(resize) => mirror.resize(resize)?,
                TerminalFrame::Closed { reason, final_sequence } => {
                    mirror.draw()?;
                    if mirror.next == final_sequence {
                        return Ok(());
                    }
                    return Err(Error::Text(reason));
                }
                TerminalFrame::Answer(_) => {}
            },
            size = resizes.changed() => {
                if let Ok((cols, rows)) = size {
                    local_host::write_resize(&mut writer, cols, rows).await?;
                }
            }
            _ = drawing.tick(), if !mirror.drawn => mirror.draw()?,
        }
    }
}

/// The session's screen as this command holds it, and the place in its output up to which it goes.
struct Mirror {
    terminal: Terminal,
    next: u64,
    drawn: bool,
}

impl Mirror {
    fn new(snapshot: &[u8], console: bool, next: u64) -> Result<Self> {
        let terminal =
            Terminal::from_snapshot(snapshot, TerminalPolicy { console }).map_err(failed)?;
        Ok(Self {
            terminal,
            next,
            drawn: false,
        })
    }

    fn write(&mut self, output: &[u8], sequence: u64) -> Result<()> {
        if sequence < self.next {
            return Ok(());
        }
        if sequence != self.next {
            return Err(Error::Invalid(
                "terminal stream lost output. Reconnect to restore it.".into(),
            ));
        }
        drop(self.terminal.write(output).map_err(failed)?);
        self.next = sequence
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("terminal sequence exhausted".into()))?;
        self.drawn = false;
        Ok(())
    }

    fn resize(&mut self, size: Resize) -> Result<()> {
        if size.at_sequence != self.next {
            return Err(Error::Invalid(
                "terminal resize crossed its output boundary".into(),
            ));
        }
        let cell = size.cell;
        let resized = self
            .terminal
            .resize(size.cols, size.rows, cell.width, cell.height);
        drop(resized.map_err(failed)?);
        self.drawn = false;
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        if std::mem::replace(&mut self.drawn, true) {
            return Ok(());
        }
        let screen = self.terminal.format_finite_cli_replay().map_err(failed)?;
        let mut output = io::stdout().lock();
        output.write_all(b"\x1b[?2026h")?;
        let written = output.write_all(&screen);
        let ended = output.write_all(b"\x1b[?2026l");
        written?;
        ended?;
        output.flush()?;
        Ok(())
    }
}

fn failed(error: ghostty_vt::Error) -> Error {
    Error::Other(error.to_string())
}

/// A screen of its own for the session. When this ends, the terminal shows again what it showed before.
fn own_screen() -> Result<DropGuard<RawMode, impl FnOnce(RawMode)>> {
    let raw = RawMode::enter()?;
    io::stdout().write_all(b"\x1b[?1049h")?;
    Ok(DropGuard::new(raw, |raw| {
        drop(io::stdout().write_all(b"\x1b[?1049l"));
        drop(io::stdout().flush());
        drop(raw);
    }))
}

/// What the person types, as it comes.
fn typed() -> mpsc::Receiver<Vec<u8>> {
    let (sender, typed) = mpsc::channel(64);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        let mut buffer = [0u8; 4096];
        while let Ok(count) = input.read(&mut buffer) {
            if count == 0 || sender.blocking_send(buffer[..count].to_vec()).is_err() {
                break;
            }
        }
    });
    typed
}

/// What goes to the session of what the person typed. None when they leave it.
fn keys(typed: &[u8], escaped: &mut bool) -> Option<Vec<u8>> {
    let mut keys = Vec::with_capacity(typed.len() + 1);
    for &byte in typed {
        if std::mem::take(escaped) {
            if byte == b'.' {
                return None;
            }
            keys.push(ESCAPE);
            if byte == ESCAPE {
                continue;
            }
        } else if byte == ESCAPE {
            *escaped = true;
            continue;
        }
        keys.push(byte);
    }
    Some(keys)
}
