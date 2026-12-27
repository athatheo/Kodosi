//! What goes to one viewer of a document, as far as it keeps up.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use tokio::sync::mpsc;

const FRAMES: usize = 256;
const MOST_WAITING: usize = 8 * 1024 * 1024;

pub(crate) struct Outgoing {
    frames: mpsc::Sender<Arc<[u8]>>,
    pub(crate) waiting: Arc<AtomicUsize>,
}

impl Outgoing {
    pub(crate) fn channel() -> (Self, mpsc::Receiver<Arc<[u8]>>) {
        let (frames, incoming) = mpsc::channel(FRAMES);
        (
            Self {
                frames,
                waiting: Arc::default(),
            },
            incoming,
        )
    }

    pub(super) fn send(&self, frame: &Arc<[u8]>, catchup: bool) -> bool {
        let permit = match self.frames.try_reserve() {
            Ok(permit) => permit,
            // A closed writer has already queued Left behind its edits.
            Err(mpsc::error::TrySendError::Closed(())) => return true,
            Err(mpsc::error::TrySendError::Full(())) => return false,
        };
        // A single snapshot may exceed the normal backlog. Repeated joins
        // and asset requests must still be bounded for a stalled reader.
        let limit = if catchup {
            document::MOST_HISTORY_BYTES as usize
        } else {
            MOST_WAITING
        };
        if self.waiting.load(Ordering::Relaxed) > limit {
            return false;
        }
        self.waiting.fetch_add(frame.len(), Ordering::Relaxed);
        permit.send(Arc::clone(frame));
        true
    }
}
