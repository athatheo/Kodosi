//! The task that brings the frames of one pipe to its app, also across a connection that comes back.

use std::time::Duration;

use bytes::Bytes;
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};
use uuid::Uuid;

use super::{
    super::{Scope, clients::Carrier},
    video::{Outlet, Video, next_took},
};
use crate::{
    EventBody,
    chat::{ChatFrame, ChatPerson, Frame},
    clock::until,
    terminal::SessionChange,
    text::Text,
};

const PATIENCE: Duration = Duration::from_millis(1500);

pub(super) enum News {
    Open {
        attempt: Uuid,
        frames: mpsc::Receiver<Vec<u8>>,
        sender: mpsc::Sender<Vec<u8>>,
        scope: Scope,
    },
    Watch(Outlet),
    Down {
        reason: Option<Text>,
        scope: Scope,
    },
}

pub(super) enum ChatReader {
    /// Only the app can see unsent words. Remember the last conversation it saw.
    App(Option<String>),
    Other,
}

pub(super) struct Delivery {
    pub(super) pipe: Uuid,
    pub(super) chat: Option<ChatReader>,
    /// Whose session it is, when it is somebody else's.
    pub(super) owner: Option<ChatPerson>,
    pub(super) carrier: Carrier,
    pub(super) scope: Scope,
    pub(super) news: mpsc::UnboundedReceiver<News>,
    pub(super) ended: mpsc::Sender<SessionChange>,
    pub(super) frames: Option<(Uuid, mpsc::Receiver<Vec<u8>>)>,
    pub(super) carried: bool,
    pub(super) lost_at: Option<Instant>,
    pub(super) reason: Option<Text>,
    pub(super) told: bool,
    pub(super) video: Option<Video>,
}

impl Delivery {
    pub(super) async fn run(self, closed: oneshot::Receiver<Scope>) {
        // Closing the pipe must release the stream even if a direct client stops reading.
        let carrier = self.carrier.clone();
        let pipe = self.pipe.to_string();
        let close = tokio::select! {
            biased;
            close = closed => close,
            () = self.forward() => return,
        };
        // A missing session closes the view. A client closing its own pipe
        // simply drops the sender and needs no final notification.
        if let Ok(scope) = close {
            carrier.send(&scope, EventBody::PipeClosed { pipe }).await;
        }
    }

    async fn forward(mut self) {
        loop {
            let attempt = self.attempt();
            let display = self
                .video
                .as_mut()
                .and_then(|video| video.update_display(attempt));
            let takes = self.video.as_ref().is_none_or(Video::takes_more);
            let room = self.video.as_ref().and_then(Video::wants_room);
            let stale = self
                .video
                .as_ref()
                .filter(|_| display.is_none())
                .and_then(Video::stale_due);
            // An open pipe is not lost, however long its host waits to be asked.
            let down = self.frames.is_none() && !self.told;
            let patience = self.lost_at.filter(|_| down).map(|at| at + PATIENCE);
            let going = tokio::select! {
                Some(news) = self.news.recv() => self.heard(news).await,
                frame = next_frame(&mut self.frames), if takes => match frame {
                    Some(frame) => self.carry(frame).await,
                    None => self.lost().await,
                },
                took = next_took(&mut self.video) => {
                    if let Some(video) = &mut self.video {
                        video.took(took, attempt);
                    }
                    true
                }
                permit = room_on(room) => {
                    if let Some(video) = &mut self.video {
                        video.room(permit);
                    }
                    true
                }
                _ = room_on(display) => true,
                () = until(stale) => {
                    if let Some(video) = &mut self.video {
                        video.go_stale();
                    }
                    true
                }
                () = until(patience) => {
                    self.tell_lost().await
                }
            };
            if !going {
                return;
            }
        }
    }

    fn attempt(&self) -> Option<Uuid> {
        self.frames.as_ref().map(|(attempt, _)| *attempt)
    }

    async fn heard(&mut self, news: News) -> bool {
        match news {
            News::Open {
                attempt,
                frames,
                sender,
                scope,
            } => {
                self.scope = scope;
                self.frames = Some((attempt, frames));
                self.carried = false;
                // Report another loss even if this attempt ends before its first frame.
                // Only a frame resets the grace period.
                self.reason = None;
                self.told = false;
                if let Some(video) = &mut self.video {
                    video.opened(Some(sender));
                }
                let pipe = self.pipe.to_string();
                self.send(EventBody::PipeOpened { pipe }).await
            }
            News::Watch(outlet) => {
                if let Some(video) = &mut self.video {
                    video.watched(outlet);
                }
                true
            }
            News::Down { reason, scope } => {
                self.scope = scope;
                self.frames = None;
                if let Some(video) = &mut self.video {
                    video.opened(None);
                }
                self.lost_at.get_or_insert_with(Instant::now);
                let changed = self.reason != reason;
                self.reason = reason;
                !(self.told && changed) || self.tell_lost().await
            }
        }
    }

    async fn carry(&mut self, frame: Vec<u8>) -> bool {
        if !self.carried {
            self.carried = true;
            self.lost_at = None;
        }
        if let Some(video) = &mut self.video {
            video.queue(Bytes::from(frame));
            return true;
        }
        let Some(reader) = &mut self.chat else {
            return self.deliver(frame).await;
        };

        // Skip items and message bodies. Only a snapshot or a facts change names a
        // conversation. An empty set of facts, like a null key, ends the old one.
        #[derive(serde::Deserialize)]
        struct Facts {
            #[serde(rename = "draftKey")]
            key: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct Snapshot {
            facts: Facts,
        }
        #[derive(serde::Deserialize)]
        struct Update<'a> {
            #[serde(borrow)]
            changes: Vec<Change<'a>>,
        }
        #[derive(serde::Deserialize)]
        struct Change<'a> {
            change: &'a str,
            facts: Option<Facts>,
        }

        let pipe = self.pipe;
        let facts = match serde_json::from_slice::<Frame<Snapshot, Update>>(&frame) {
            Ok(Frame::Sent { id, refusal }) => {
                let sent = SessionChange::ChatSent { pipe, id, refusal };
                return self.ended.send(sent).await.is_ok();
            }
            Ok(Frame::Picture(part)) => {
                let picture = SessionChange::ChatPicture {
                    pipe,
                    attempt: self.attempt(),
                    part,
                };
                return self.ended.send(picture).await.is_ok();
            }
            // Only this device writes into its message box, and no app asks for an answer.
            Ok(Frame::Draft { .. } | Frame::Answered { .. }) | Err(_) => return true,
            Ok(Frame::Snapshot(snapshot)) => Some(snapshot.facts),
            Ok(Frame::Update(update)) => update
                .changes
                .into_iter()
                .rfind(|change| change.change == "facts")
                .and_then(|change| change.facts),
            Ok(Frame::AnswerRejected(_)) => None,
        };
        // Deliver the local draft before the first frame that names its conversation.
        if let (ChatReader::App(previous), Some(facts)) = (reader, facts)
            && *previous != facts.key
        {
            *previous = facts.key;
            if let Some(key) = previous.clone()
                && !self.tell_draft(key).await
            {
                return false;
            }
        }
        let frame = self.signed(&frame).unwrap_or(frame);
        // The words of a step are in the language of the device that shows them.
        let Ok(frame) = std::str::from_utf8(&frame) else {
            return true;
        };
        let frame = crate::text::rendered(frame, crate::text::language());
        self.deliver(frame.into_bytes()).await
    }

    /// The same frame with the owner of the session under the words that have no sender, if there are some.
    fn signed(&self, frame: &[u8]) -> Option<Vec<u8>> {
        let owner = self.owner.as_ref()?;
        let mut frame = serde_json::from_slice::<ChatFrame>(frame).ok()?;
        let signed = frame.sign(owner);
        signed.then(|| serde_json::to_vec(&frame).ok()).flatten()
    }

    async fn tell_draft(&mut self, key: String) -> bool {
        let (reply, draft) = oneshot::channel();
        let named = SessionChange::ChatNamed {
            pipe: self.pipe,
            key: key.clone(),
            reply,
        };
        if self.ended.send(named).await.is_err() {
            return false;
        }
        let draft = draft.await.unwrap_or_default();
        match serde_json::to_vec(&ChatFrame::Draft { key, draft }) {
            Ok(frame) => self.deliver(frame).await,
            Err(_) => true,
        }
    }

    async fn deliver(&self, frame: Vec<u8>) -> bool {
        self.carrier.frame(self.pipe, frame.into()).await
    }

    async fn lost(&mut self) -> bool {
        let Some((attempt, _)) = self.frames.take() else {
            return true;
        };
        if let Some(video) = &mut self.video {
            video.opened(None);
        }
        self.lost_at.get_or_insert_with(Instant::now);
        self.ended
            .send(SessionChange::PipeEnded {
                pipe: self.pipe,
                attempt,
                carried: self.carried,
            })
            .await
            .is_ok()
    }

    async fn tell_lost(&mut self) -> bool {
        self.told = true;
        self.send(EventBody::PipeLost {
            pipe: self.pipe.to_string(),
            message: self.reason.clone(),
        })
        .await
    }

    async fn send(&self, event: EventBody) -> bool {
        self.carrier.send(&self.scope, event).await
    }
}

async fn next_frame(frames: &mut Option<(Uuid, mpsc::Receiver<Vec<u8>>)>) -> Option<Vec<u8>> {
    match frames {
        Some((_, frames)) => frames.recv().await,
        None => std::future::pending().await,
    }
}

async fn room_on<T>(stream: Option<mpsc::Sender<T>>) -> Option<mpsc::OwnedPermit<T>> {
    match stream {
        Some(stream) => stream.reserve_owned().await.ok(),
        None => std::future::pending().await,
    }
}
