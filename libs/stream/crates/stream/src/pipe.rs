//! A worker that people watch, and the pipe of each viewer to it.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::Bytes;
use serde::{Serialize, de::DeserializeOwned};
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};

use crate::{
    Pictures, sound,
    viewer::{self, Viewer},
};

/// Sound that waited longer than this comes too late to be heard.
pub const SOUND_LIFETIME: Duration = Duration::from_millis(40);

/// A change of a worker's state that someone else asks for.
pub type Step<T> = Box<dyn FnOnce(&mut T) + Send>;

/// The way to a worker, which takes one step after the other.
pub struct Steps<T>(mpsc::Sender<Step<T>>);

impl<T> Clone for Steps<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: 'static> Steps<T> {
    pub fn new(room: usize) -> (Self, mpsc::Receiver<Step<T>>) {
        let (steps, taken) = mpsc::channel(room);
        (Self(steps), taken)
    }

    /// Says no once the worker ended.
    pub async fn tell(&self, step: impl FnOnce(&mut T) + Send + 'static) -> bool {
        self.0.send(Box::new(step)).await.is_ok()
    }

    /// The answer of the worker, or nothing once it ended.
    pub async fn ask<A: Send + 'static>(
        &self,
        step: impl FnOnce(&mut T) -> A + Send + 'static,
    ) -> Option<A> {
        let (reply, answer) = oneshot::channel();
        self.tell(move |worker| drop(reply.send(step(worker))))
            .await;
        answer.await.ok()
    }

    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    pub fn same(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

/// A worker that viewers watch.
pub trait Room: 'static {
    /// What a viewer can say.
    type Said: DeserializeOwned + Send + 'static;
    /// Everything that a viewer should know.
    type State: Serialize + Send + 'static;
    /// What moves all the time.
    type Motion: Serialize + Send + 'static;

    /// The number of the last pipe that the viewer opened. An older one has no say any more.
    fn place(&self, viewer: &str) -> Option<u64>;
    fn said(&mut self, viewer: &str, said: Self::Said);
    fn left(&mut self, viewer: &str);
}

/// The viewer's end of a pipe, from the wish to join until the last thing it gets.
pub struct Pipe<R: Room> {
    viewer: String,
    number: u64,
    steps: Steps<R>,
    mailbox: Arc<Mailbox<R::State, R::Motion>>,
    closed: oneshot::Receiver<()>,
    runtime: Handle,
}

/// The worker's end. Releasing it closes the pipe.
pub struct Place<S, M> {
    pub viewer: Viewer,
    pub number: u64,
    pub mailbox: Arc<Mailbox<S, M>>,
    _open: oneshot::Sender<()>,
}

impl<R: Room> Pipe<R> {
    pub fn new(viewer: Viewer, steps: Steps<R>) -> (Self, Place<R::State, R::Motion>) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (open, closed) = oneshot::channel();
        let pipe = Self {
            viewer: viewer.id.clone(),
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            steps,
            mailbox: Arc::default(),
            closed,
            runtime: Handle::current(),
        };
        let place = Place {
            viewer,
            number: pipe.number,
            mailbox: Arc::clone(&pipe.mailbox),
            _open: open,
        };
        (pipe, place)
    }

    fn step(&self, step: impl FnOnce(&mut R, &str) + Send + 'static) -> Step<R> {
        let (viewer, number) = (self.viewer.clone(), self.number);
        Box::new(move |room| {
            if room.place(&viewer) == Some(number) {
                step(room, &viewer);
            }
        })
    }

    /// Says no once the worker ended.
    pub async fn send(&self, said: R::Said) -> bool {
        let step = self.step(move |room, viewer| room.said(viewer, said));
        self.steps.0.send(step).await.is_ok()
    }

    pub async fn receive(&mut self) -> Option<Bytes> {
        while matches!(
            self.closed.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ) {
            if let Some(message) = self.mailbox.next() {
                return Some(message);
            }
            tokio::select! {
                () = self.mailbox.pictures.ready.notified() => {}
                _ = &mut self.closed => {}
            }
        }
        None
    }
}

impl<R: Room> Drop for Pipe<R> {
    fn drop(&mut self) {
        let leave = self.step(R::left);
        if let Err(mpsc::error::TrySendError::Full(leave)) = self.steps.0.try_send(leave) {
            let steps = self.steps.clone();
            self.runtime
                .spawn(async move { drop(steps.0.send(leave).await) });
        }
    }
}

/// What a worker tells besides pictures and sound.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum News<S, M> {
    /// It goes before everything else.
    State(S),
    /// It takes turns with the pictures.
    Motion(M),
}

/// What waits for one viewer. Newer news take the place of older ones.
pub struct Mailbox<S, M> {
    pub pictures: Arc<Pictures>,
    waiting: Mutex<Waiting<S, M>>,
}

struct Waiting<S, M> {
    news: Option<News<S, M>>,
    sound: VecDeque<(Instant, Bytes)>,
    after_motion: bool,
    after_sound: bool,
}

impl<S, M> Default for Mailbox<S, M> {
    fn default() -> Self {
        Self {
            pictures: Arc::default(),
            waiting: Mutex::new(Waiting {
                news: None,
                sound: VecDeque::new(),
                after_motion: false,
                after_sound: false,
            }),
        }
    }
}

impl<S, M> Waiting<S, M> {
    fn take_sound(&mut self) -> Option<Bytes> {
        while let Some((at, message)) = self.sound.pop_front() {
            if at.elapsed() <= SOUND_LIFETIME {
                self.after_sound = true;
                return Some(message);
            }
        }
        None
    }
}

impl<S: Serialize, M: Serialize> Mailbox<S, M> {
    fn waiting(&self) -> MutexGuard<'_, Waiting<S, M>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes new news of those that wait.
    pub fn put(&self, news: impl FnOnce(Option<News<S, M>>) -> News<S, M>) {
        let mut waiting = self.waiting();
        waiting.news = Some(news(waiting.news.take()));
        drop(waiting);
        self.pictures.ready.notify_one();
    }

    pub fn hear(&self, sound: Bytes, at: Instant) {
        let mut waiting = self.waiting();
        if waiting.sound.len() == sound::MAX_QUEUED {
            waiting.sound.pop_front();
        }
        waiting.sound.push_back((at, sound));
        drop(waiting);
        self.pictures.ready.notify_one();
    }

    pub fn silence(&self) {
        self.waiting().sound.clear();
    }

    pub fn next(&self) -> Option<Bytes> {
        let mut waiting = self.waiting();
        if !matches!(waiting.news, Some(News::State(_))) {
            if !waiting.after_sound
                && let Some(sound) = waiting.take_sound()
            {
                return Some(sound);
            }
            if (waiting.after_motion || waiting.news.is_none())
                && let Some(picture) = self.pictures.take()
            {
                (waiting.after_motion, waiting.after_sound) = (false, false);
                return Some(picture);
            }
        }
        let Some(news) = waiting.news.take() else {
            return waiting.take_sound();
        };
        waiting.after_motion = matches!(news, News::Motion(_));
        waiting.after_sound = false;
        drop(waiting);
        Some(viewer::json(&news))
    }
}
