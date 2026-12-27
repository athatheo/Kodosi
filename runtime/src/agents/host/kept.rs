//! What was read from a program, the shell or the disk, and stays at hand.

use std::{
    collections::HashMap,
    hash::Hash,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use tokio::sync::watch;

/// Count updates for viewers. Initialize the counter from the clock on each host startup.
#[derive(Clone)]
pub(super) struct News(Arc<watch::Sender<u64>>);

impl Default for News {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(crate::clock::now_ms())))
    }
}

impl News {
    pub(super) fn tell(&self) {
        self.0.send_modify(|count| *count += 1);
    }

    pub(super) fn count(&self) -> u64 {
        *self.0.borrow()
    }

    pub(super) fn listen(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

/// One reading. All who ask for it at the same time share it.
pub(super) struct Kept<T> {
    last: Mutex<Option<(Instant, T)>>,
    turn: tokio::sync::Mutex<()>,
    being_read: AtomicBool,
    news: Option<News>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self::new(None)
    }
}

impl<T> Kept<T> {
    const fn new(news: Option<News>) -> Self {
        Self {
            last: Mutex::new(None),
            turn: tokio::sync::Mutex::const_new(()),
            being_read: AtomicBool::new(false),
            news,
        }
    }

    /// One that tells when it is read and when it was.
    pub(super) const fn telling(news: News) -> Self {
        Self::new(Some(news))
    }

    pub(super) fn is_being_read(&self) -> bool {
        self.being_read.load(Ordering::Acquire)
    }

    fn being_read(&self, now: bool) {
        self.being_read.store(now, Ordering::Release);
        if let Some(news) = &self.news {
            news.tell();
        }
    }
}

/// Lasts as long as a reading, also as one that is given up.
struct Reading<'a, T>(&'a Kept<T>);

impl<'a, T> Reading<'a, T> {
    fn of(kept: &'a Kept<T>) -> Self {
        kept.being_read(true);
        Self(kept)
    }
}

impl<T> Drop for Reading<'_, T> {
    fn drop(&mut self) {
        self.0.being_read(false);
    }
}

impl<T: Clone> Kept<T> {
    /// What was read last, and when. It waits for nothing.
    pub(super) fn last(&self) -> Option<(Instant, T)> {
        lock(&self.last).clone()
    }

    /// The last reading while it is `good`, else what `read` brings.
    pub(super) async fn get(
        &self,
        good: impl FnOnce(Instant, &T) -> bool,
        read: impl Future<Output = T>,
    ) -> T {
        let _turn = self.turn.lock().await;
        if let Some((at, value)) = self.last()
            && good(at, &value)
        {
            return value;
        }
        let _reading = Reading::of(self);
        let value = read.await;
        *lock(&self.last) = Some((Instant::now(), value.clone()));
        value
    }
}

/// Readings by what they are about.
pub(super) struct KeptBy<K, T> {
    kept: Mutex<HashMap<K, Arc<Kept<T>>>>,
    news: Option<News>,
}

impl<K, T> Default for KeptBy<K, T> {
    fn default() -> Self {
        Self {
            kept: Mutex::default(),
            news: None,
        }
    }
}

impl<K: Eq + Hash, T: Clone> KeptBy<K, T> {
    pub(super) fn telling(news: News) -> Self {
        Self {
            news: Some(news),
            ..Self::default()
        }
    }

    pub(super) fn of(&self, key: K) -> Arc<Kept<T>> {
        let mut kept = lock(&self.kept);
        let kept = kept.entry(key);
        Arc::clone(kept.or_insert_with(|| Arc::new(Kept::new(self.news.clone()))))
    }

    pub(super) fn last(&self, key: &K) -> Option<(Instant, T)> {
        lock(&self.kept).get(key)?.last()
    }

    /// Forgets the others, also those that are still being read.
    pub(super) fn keep_only(&self, wanted: impl Fn(&K) -> bool) {
        lock(&self.kept).retain(|key, _| wanted(key));
    }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
