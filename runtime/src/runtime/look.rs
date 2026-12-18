use std::path::Path;

use tokio::sync::watch;

use super::saver::Saver;
use crate::terminal::TerminalLook;

pub(super) struct HostLook {
    look: watch::Sender<TerminalLook>,
    saver: Saver,
}

impl HostLook {
    pub(super) fn load(data_root: &Path) -> Self {
        let (look, saver) = Saver::load(
            data_root.join("terminal-look.json"),
            "the look of the terminals",
        );
        Self {
            look: watch::channel(look).0,
            saver,
        }
    }

    pub(super) fn now(&self) -> TerminalLook {
        *self.look.borrow()
    }

    pub(super) fn watch(&self) -> watch::Receiver<TerminalLook> {
        self.look.subscribe()
    }

    pub(super) fn change(&self, look: TerminalLook) -> bool {
        let changed = self
            .look
            .send_if_modified(|now| std::mem::replace(now, look) != look);
        if changed {
            self.saver.save_json(&look);
        }
        changed
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}
