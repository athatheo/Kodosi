use std::{collections::VecDeque, time::Duration};

use bytes::Bytes;
use tokio::{io::AsyncWriteExt as _, process::Child};

use super::{Live, News, capture::reshaped, control::Interruption, tokio_now};
use crate::{
    host::Writing,
    link::{self, Access, Away, FromHelper, MOST_CLIPBOARD, Message, Pointer, Sources, ToHelper},
    wire::Motion,
};

/// The helper takes each message at once, so one that leaves this many waiting hangs.
const MOST_WAITING: usize = 4096;
const QUIT_LIMIT: Duration = Duration::from_secs(2);

/// The line to the helper.
pub(super) struct Line {
    writer: Writing,
    child: Option<Child>,
    waiting: VecDeque<ToHelper>,
    sending: Bytes,
}

impl Line {
    pub(super) fn new(writer: Writing, child: Option<Child>) -> Self {
        Self {
            writer,
            child,
            waiting: VecDeque::new(),
            sending: Bytes::new(),
        }
    }

    /// `passes` says that the pointer only passes, so the place before it does not count any more.
    pub(super) fn say(&mut self, message: ToHelper, passes: bool) {
        let passed = |said: &mut ToHelper| match said {
            ToHelper::Input { input } | ToHelper::WindowInput { input, .. } => input.hover(),
            _ => false,
        };
        if passes {
            self.waiting.pop_back_if(passed);
        }
        self.waiting.push_back(message);
    }

    /// The input that is not played yet belongs to someone who lost the window.
    pub(super) fn take_back(&mut self) {
        self.waiting
            .retain(|said| !matches!(said, ToHelper::WindowInput { .. }));
    }

    pub(super) fn hangs(&self) -> bool {
        self.waiting.len() > MOST_WAITING
    }

    /// Resume writing at the last offset even if the previous write was cancelled. Return false if the helper is gone.
    pub(super) async fn write(&mut self) -> bool {
        if self.sending.is_empty() {
            let Some(next) = self.waiting.pop_front() else {
                return std::future::pending().await;
            };
            self.sending = link::json(&next);
        }
        let written = self.writer.write_buf(&mut self.sending).await;
        written.is_ok_and(|written| written > 0)
    }

    pub(super) async fn end(mut self) {
        let ended = async {
            while !(self.waiting.is_empty() && self.sending.is_empty()) && self.write().await {}
            drop(self.writer);
            if let Some(child) = &mut self.child {
                drop(child.wait().await);
            }
        };
        drop(tokio::time::timeout(QUIT_LIMIT, ended).await);
    }
}

impl Live {
    pub(super) fn hear(&mut self, message: Message<FromHelper>) {
        let said = match message {
            Message::Frame {
                generation,
                picture,
            } => {
                if self.shows(generation) {
                    self.frame(picture);
                }
                return;
            }
            Message::Said(said) => said,
        };
        match said {
            FromHelper::Hello { .. } => {}
            FromHelper::Sources { sources } => self.follow_sources(sources),
            FromHelper::Access { access } => self.follow_access(access),
            FromHelper::Away { away } => self.follow_away(away),
            FromHelper::Pointer {
                generation,
                pointer,
            } => {
                if self.shows(generation) && pointer != self.pointer {
                    self.follow_pointer(pointer);
                }
            }
            FromHelper::Shape { shape } => self.shapes.remember(shape.id, shape),
            FromHelper::Copied { generation, text } => {
                if self.shows(generation) && self.bound.is_none() && text.len() <= MOST_CLIPBOARD {
                    self.copied = Some(text);
                    self.publish();
                }
            }
            FromHelper::Interrupted => self.interrupted(Interruption::Physical),
            FromHelper::Obstructed => self.interrupted(Interruption::Obstructed),
            FromHelper::Fenced { serial, accepted } => self.fenced(serial, accepted),
            FromHelper::Stopped => {
                if self.bound.is_some() {
                    self.catalog.send_modify(|catalog| catalog.stopped = true);
                } else {
                    (self.calls.stopped)();
                }
                self.over = true;
            }
            FromHelper::Failed {
                generation,
                problem,
            } => {
                if generation.is_none_or(|generation| self.shows(generation)) {
                    self.capture_failed(problem);
                }
            }
            FromHelper::Unnoticed => (self.calls.problem)(
                "nothing on the computer says who watches its screen: its desktop shows no tray and no notifications",
            ),
        }
    }

    fn follow_sources(&mut self, sources: Sources) {
        let before = self.capture;
        self.sources = sources;
        self.catalog
            .send_modify(|catalog| catalog.windows.clone_from(&self.sources.windows));
        if let Some(bound) = &self.bound
            && !self.lists(bound.target)
        {
            self.over = true;
            return;
        }
        for seat in self.seats.values_mut() {
            seat.has_sources = false;
        }
        self.show(self.next_source());
        if self.resizing.is_none() && reshaped(before, self.capture) {
            self.resizing = before.map(|capture| capture.size);
        }
    }

    fn follow_access(&mut self, access: Access) {
        self.catalog.send_modify(|catalog| catalog.access = access);
        for reply in self.looking.drain(..) {
            let _ = reply.send(access);
        }
        if self.bound.is_some() && !(access.screen && access.input) {
            self.over = true;
            return;
        }
        if self.access.input && !access.input {
            self.release_inputs();
        }
        if access != std::mem::replace(&mut self.access, access) {
            self.failed_at = None;
            self.update_capture();
            self.dirty = true;
        }
    }

    fn follow_away(&mut self, away: Option<Away>) {
        self.catalog.send_modify(|catalog| catalog.away = away);
        if self.bound.is_some() && away.is_some() {
            self.over = true;
            return;
        }
        self.away = away;
        self.failed_at = None;
        self.update_capture();
        self.dirty = true;
    }

    /// A pointer that only moved goes out by itself, without the rest of the state.
    fn follow_pointer(&mut self, pointer: Option<Pointer>) {
        let shape = |pointer: Option<Pointer>| pointer.map(|at| at.shape);
        let moved = shape(pointer).is_none_or(|new| Some(new) == shape(self.pointer));
        self.pointer = pointer;
        if self.dirty || !moved {
            self.publish();
            return;
        }
        for seat in self.seats.values_mut().filter(|seat| seat.watching) {
            let given = &mut seat.given;
            seat.place.mailbox.put(|news| match news {
                Some(News::State(mut state)) => {
                    state.pointer = pointer;
                    if pointer.is_none() {
                        state.take_back_shapes(given);
                    }
                    News::State(state)
                }
                _ => News::Motion(Motion { pointer }),
            });
        }
    }

    fn capture_failed(&mut self, problem: String) {
        if self.failure.as_ref() != Some(&problem) {
            (self.calls.problem)(&format!("the screen's capture failed: {problem}"));
            self.failure = Some(problem);
        }
        self.stop_video();
        self.capture = None;
        self.failed_at = Some(tokio_now());
    }
}
