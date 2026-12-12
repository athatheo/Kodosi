use std::{io, path::Path, sync::Arc, time::Duration};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::{sync::Notify, time::Instant};

use crate::disk::Stamp;

const POLL: Duration = Duration::from_secs(1);
const SETTLE: Duration = Duration::from_millis(40);
const REPLACE: Duration = Duration::from_millis(250);

pub(super) enum State {
    Present(Stamp),
    Waiting,
    Removed,
}

pub(super) struct Watch {
    _watcher: Option<RecommendedWatcher>,
    notice: Arc<Notify>,
    check: Instant,
    pending: bool,
    missing: bool,
}

impl Watch {
    pub(super) async fn start(path: &Path) -> Self {
        let notice = Arc::new(Notify::new());
        let wake = Arc::clone(&notice);
        let path = path.to_owned();
        let watcher = tokio::task::spawn_blocking(move || listen(&path, wake))
            .await
            .ok()
            .flatten();
        Self {
            _watcher: watcher,
            notice,
            check: Instant::now() + POLL,
            pending: false,
            missing: false,
        }
    }

    pub(super) async fn inspect(&mut self, path: &Path) -> State {
        match tokio::fs::metadata(path).await {
            Ok(metadata) => {
                self.missing = false;
                State::Present(Stamp::of(&metadata))
            }
            // Editors that unlink before renaming briefly leave no file.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if self.missing {
                    return State::Removed;
                }
                self.missing = true;
                self.check = Instant::now() + REPLACE;
                self.pending = true;
                State::Waiting
            }
            Err(_) => State::Waiting,
        }
    }

    // Commands can cancel this wait. Keep the deadline on the watch, and
    // never let a burst of writes postpone the file check indefinitely.
    pub(super) async fn changed(&mut self) {
        loop {
            tokio::select! {
                () = self.notice.notified(), if !self.pending => {
                    self.pending = true;
                    self.check = Instant::now() + SETTLE;
                }
                () = tokio::time::sleep_until(self.check) => {
                    self.pending = false;
                    self.check = Instant::now() + POLL;
                    return;
                }
            }
        }
    }
}

fn listen(path: &Path, wake: Arc<Notify>) -> Option<RecommendedWatcher> {
    // Watch the parent so atomic saves keep working after the inode changes.
    // The periodic check covers network mounts and missing OS notifications.
    let target = path.to_owned();
    let handler = move |event: notify::Result<Event>| {
        if let Ok(event) = event
            && !event.need_rescan()
            && !event.paths.contains(&target)
        {
            return;
        }
        wake.notify_one();
    };
    let config =
        Config::default().with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE);
    let mut watcher = RecommendedWatcher::new(handler, config).ok()?;
    watcher
        .watch(path.parent()?, RecursiveMode::NonRecursive)
        .ok()?;
    Some(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_command_cannot_cancel_a_pending_notice_or_the_fallback_check() {
        let mut watch = Watch::start(Path::new("")).await;
        assert!(watch._watcher.is_none());
        let start = Instant::now();
        watch.notice.notify_one();
        assert!(
            tokio::time::timeout(SETTLE / 2, watch.changed())
                .await
                .is_err()
        );
        assert_eq!(watch.check, start + SETTLE);
        watch.changed().await;
        assert!(start.elapsed() < POLL);

        let fallback = watch.check;
        watch.changed().await;
        assert!(Instant::now() >= fallback);
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_path_gets_one_grace_period_per_replacement() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("document.txt");
        let mut watch = Watch::start(&path).await;
        assert!(matches!(watch.inspect(&path).await, State::Waiting));
        let check = watch.check;
        std::fs::write(&path, b"new version")?;
        watch.notice.notify_one();
        watch.changed().await;
        assert!(Instant::now() >= check);
        assert!(matches!(watch.inspect(&path).await, State::Present(_)));
        std::fs::remove_file(&path)?;
        assert!(matches!(watch.inspect(&path).await, State::Waiting));
        watch.changed().await;
        assert!(matches!(watch.inspect(&path).await, State::Removed));
        Ok(())
    }
}
