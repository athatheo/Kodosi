use std::{
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::Arc,
};

use bytes::Bytes;
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::watch;

pub(super) const MOST_SETTINGS_BYTES: usize = 1024 * 1024;

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path, limit: usize) -> io::Result<T> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the saved file is too large",
        ));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(feature = "host")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SaveState {
    Pending,
    Saved,
    Failed,
}

pub(crate) struct Saver {
    what: &'static str,
    newest: watch::Sender<(u64, Bytes)>,
    done: watch::Receiver<(u64, bool)>,
}

impl Saver {
    pub(crate) fn load<T: DeserializeOwned + Default>(
        file: PathBuf,
        what: &'static str,
    ) -> (T, Self) {
        let value = read_json(&file, MOST_SETTINGS_BYTES).unwrap_or_default();
        (value, Self::file(file, what))
    }

    pub(crate) fn file(file: PathBuf, what: &'static str) -> Self {
        Self::new(what, move |bytes| {
            kodosi_os::fs::write_private(&file, bytes)
        })
    }

    fn new(
        what: &'static str,
        write: impl Fn(&[u8]) -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        let (newest, mut next) = watch::channel((0, Bytes::new()));
        let (finished, done) = watch::channel((0, false));
        let write = Arc::new(write);
        tokio::spawn(async move {
            while next.changed().await.is_ok() {
                let (number, bytes) = next.borrow_and_update().clone();
                let write = Arc::clone(&write);
                let written = tokio::task::spawn_blocking(move || write(&bytes))
                    .await
                    .map_err(io::Error::other)
                    .flatten();
                if let Err(error) = &written {
                    tracing::warn!(%error, "could not save {what}");
                }
                finished.send_replace((number, written.is_err()));
            }
        });
        Self { what, newest, done }
    }

    pub(crate) fn save_json(&self, value: &impl Serialize) {
        let what = self.what;
        match serde_json::to_vec(value) {
            Ok(bytes) if bytes.len() <= MOST_SETTINGS_BYTES => self.save(bytes),
            Ok(_) => tracing::warn!("could not save {what}: the file would be too large"),
            Err(error) => tracing::warn!(%error, "could not save {what}"),
        }
    }

    pub(super) fn save(&self, bytes: Vec<u8>) {
        self.newest.send_modify(|(number, newest)| {
            *number += 1;
            *newest = Bytes::from(bytes);
        });
    }

    #[cfg(feature = "host")]
    pub(super) fn state(&self) -> SaveState {
        let number = self.newest.borrow().0;
        let (done, failed) = *self.done.borrow();
        if done < number {
            SaveState::Pending
        } else if failed {
            SaveState::Failed
        } else {
            SaveState::Saved
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn retry_failed(&self) -> bool {
        if self.state() != SaveState::Failed {
            return false;
        }
        self.newest.send_modify(|(number, _)| *number += 1);
        true
    }

    pub(crate) async fn saved(&self) {
        let number = self.newest.borrow().0;
        let mut done = self.done.clone();
        drop(done.wait_for(|(done, _)| *done >= number).await);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, mpsc};

    use super::*;

    #[tokio::test]
    async fn a_setting_too_large_to_reopen_does_not_replace_the_last_usable_copy() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("settings.json");
        let saver = Saver::file(file.clone(), "the setting");
        saver.save_json(&"kept");
        saver.saved().await;
        saver.save_json(&"x".repeat(MOST_SETTINGS_BYTES));
        saver.saved().await;
        let (reopened, _) = Saver::load::<String>(file, "the setting");
        assert_eq!(reopened, "kept");
    }

    #[tokio::test]
    async fn the_saves_during_a_write_make_one_write_of_the_newest_after_it() {
        let written = Arc::new(Mutex::new(Vec::new()));
        let (started, mut starts) = tokio::sync::mpsc::unbounded_channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let saver = Saver::new("numbers", {
            let written = Arc::clone(&written);
            move |bytes: &[u8]| {
                started.send(()).unwrap();
                if bytes == b"1" {
                    released.lock().unwrap().recv().unwrap();
                }
                written.lock().unwrap().push(bytes.to_vec());
                Ok(())
            }
        });
        saver.save(b"1".to_vec());
        starts.recv().await.unwrap();
        for number in 2..=9 {
            saver.save(number.to_string().into_bytes());
        }
        #[cfg(feature = "host")]
        assert_eq!(saver.state(), SaveState::Pending);
        release.send(()).unwrap();
        saver.saved().await;
        assert_eq!(*written.lock().unwrap(), [b"1".to_vec(), b"9".to_vec()]);
    }

    #[cfg(feature = "host")]
    #[tokio::test]
    async fn a_failed_write_is_known_until_a_write_succeeds() {
        let saver = Saver::new("numbers", |bytes: &[u8]| {
            (bytes != b"full").ok_or_else(|| io::Error::other("the disk is full"))
        });
        saver.save(b"full".to_vec());
        saver.saved().await;
        assert_eq!(saver.state(), SaveState::Failed);
        saver.save(b"1".to_vec());
        saver.saved().await;
        assert_eq!(saver.state(), SaveState::Saved);
    }
}
