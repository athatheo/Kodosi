//! What someone copies at a Mac or a Windows computer.

use tokio::{sync::mpsc, task::JoinHandle};

use crate::desktop::Event;
#[cfg(target_os = "macos")]
use crate::mac::clipboard;
#[cfg(windows)]
use crate::windows::clipboard;

/// Report new clipboard text until this subscription ends.
pub(crate) struct Copying(JoinHandle<()>);

impl Copying {
    pub(crate) fn start(reading: u64, events: mpsc::UnboundedSender<Event>) -> Self {
        let mut seen = clipboard::count();
        Self(tokio::spawn(async move {
            loop {
                clipboard::changed().await;
                let count = clipboard::count();
                if count == std::mem::replace(&mut seen, count) {
                    continue;
                }
                let copied = tokio::task::spawn_blocking(clipboard::copied).await;
                if let Ok(Some(text)) = copied {
                    drop(events.send(Event::Copied { reading, text }));
                }
            }
        }))
    }
}

impl Drop for Copying {
    fn drop(&mut self) {
        self.0.abort();
    }
}
