use std::{
    collections::VecDeque,
    future::poll_fn,
    pin::Pin,
    task::{Context, Poll, ready},
};

use futures_util::FutureExt as _;

use super::{
    Bytes, Frame, HostRequest, MOST_PIPES, Media, PIPE_QUEUE, Result, Uuid, media, mpsc, oneshot,
    pipe,
};
use crate::canvas::{BROWSER_PIPE, SCREEN_PIPE};

#[derive(Default)]
pub(super) struct Pipes {
    open: VecDeque<Open>,
    pub(super) queued: VecDeque<Frame>,
}

struct Open {
    id: Uuid,
    incoming: pipe::Incoming,
    output: Output,
    pending: Bytes,
    video: bool,
    flow: Option<media::Flow>,
}

enum Output {
    Opening(oneshot::Receiver<mpsc::Receiver<Vec<u8>>>),
    Open(mpsc::Receiver<Vec<u8>>),
}

impl Output {
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<Option<Vec<u8>>> {
        match self {
            Self::Open(receiver) => receiver.poll_recv(cx),
            Self::Opening(response) => {
                let Ok(mut receiver) = ready!(Pin::new(response).poll(cx)) else {
                    return Poll::Ready(None);
                };
                let item = receiver.poll_recv(cx);
                *self = Self::Open(receiver);
                item
            }
        }
    }
}

impl Open {
    fn link(&mut self, media: Option<&Media>, queued: &mut VecDeque<Frame>) {
        if !self.video {
            return;
        }
        self.flow = media.and_then(|media| media::Flow::start(media, self.incoming.frames.clone()));
        if let Some(flow) = &self.flow {
            queued.push_front(Frame::MediaOffer {
                pipe: self.id,
                flow: flow.number,
            });
        }
    }
}

impl Pipes {
    pub(super) fn open(
        &mut self,
        pipe: Uuid,
        key: String,
        name: String,
        connection_id: Uuid,
        requests: &mpsc::Sender<HostRequest>,
        media: Option<&Media>,
    ) {
        self.close(pipe);
        if self.open.len() >= MOST_PIPES {
            self.queued.push_back(Frame::PipeClose { pipe });
            return;
        }
        let (sender, mut waiting) = mpsc::channel(PIPE_QUEUE);
        let (mut ready, output) = oneshot::channel();
        let mut open = Open {
            id: pipe,
            incoming: pipe::Incoming::new(sender),
            output: Output::Opening(output),
            pending: Bytes::new(),
            video: matches!(
                key.as_str(),
                BROWSER_PIPE | SCREEN_PIPE | crate::desktop::WINDOW_PIPE
            ),
            flow: None,
        };
        open.link(media, &mut self.queued);
        self.open.push_back(open);
        let requests = requests.clone();
        tokio::spawn(async move {
            let opening = async {
                let (reply, response) = oneshot::channel();
                requests
                    .send(HostRequest::Document {
                        connection_id,
                        key,
                        name,
                        reply,
                    })
                    .await
                    .ok()?;
                response.await.ok()?.ok()
            };
            tokio::pin!(opening);
            // Closing an idle canvas cancels its open. Already accepted edits
            // still have to reach the document, even if the reader has gone.
            let ends = tokio::select! {
                biased;
                () = ready.closed() => {
                    if waiting.is_empty() {
                        return;
                    }
                    opening.await
                }
                ends = &mut opening => ends,
            };
            let Some(ends) = ends else { return };
            drop(ready.send(ends.receiver));
            while let Some(frame) = waiting.recv().await {
                if ends.sender.send(frame).await.is_err() {
                    break;
                }
            }
        });
    }

    pub(super) fn relink(&mut self, media: Option<&Media>) {
        self.queued
            .retain(|frame| !matches!(frame, Frame::MediaOffer { .. }));
        for open in &mut self.open {
            open.link(media, &mut self.queued);
        }
    }

    pub(super) fn close(&mut self, id: Uuid) {
        self.open.retain(|open| open.id != id);
        self.queued.retain(|frame| {
            !matches!(frame,
                Frame::PipeClose { pipe } | Frame::MediaOffer { pipe, .. }
                    if *pipe == id
            )
        });
    }

    pub(super) fn accept(&mut self, pipe: Uuid, more: bool, part: Bytes) -> Result<()> {
        if let Some(open) = self.open.iter_mut().find(|open| open.id == pipe)
            && !open.incoming.accept(part, more)?
        {
            self.close(pipe);
            self.queued.push_back(Frame::PipeClose { pipe });
        }
        Ok(())
    }

    pub(super) fn listening(&self) -> bool {
        !self.open.is_empty()
    }

    pub(super) fn pending(&mut self) -> bool {
        // Check for newly ready sources between sends, including during a
        // continuous transfer. The select loop waits when none are ready.
        if self.listening() {
            let _ = self.read().now_or_never();
        }
        !self.queued.is_empty() || self.open.iter().any(|open| !open.pending.is_empty())
    }

    pub(super) async fn read(&mut self) {
        // A pipe holds at most one reliable message. Other pipes and media
        // can keep moving while this message waits for network capacity.
        let (index, message) = poll_fn(|cx| {
            for (index, open) in self.open.iter_mut().enumerate() {
                if open.pending.is_empty()
                    && let Poll::Ready(message) = open.output.poll(cx)
                {
                    return Poll::Ready((index, message));
                }
            }
            Poll::Pending
        })
        .await;
        let open = &mut self.open[index];
        let Some(message) = message else {
            self.queued.push_back(Frame::PipeClose { pipe: open.id });
            self.open.remove(index);
            return;
        };
        let frame = match &open.flow {
            Some(flow) => flow.take(message).err(),
            None => Some(message),
        };
        if let Some(frame) = frame {
            open.pending = frame.into();
        } else {
            self.open.rotate_left(index + 1);
        }
    }

    pub(super) fn take(&mut self) -> Option<Frame> {
        if let Some(control) = self.queued.pop_front() {
            return Some(control);
        }
        // Rotate after each part, so a large document transfer cannot put
        // megabytes of data ahead of another canvas's next small update.
        for (index, open) in self.open.iter_mut().enumerate() {
            if let Some((more, part)) = pipe::take_part(&mut open.pending) {
                let pipe = open.id;
                self.open.rotate_left(index + 1);
                return Some(Frame::PipeData { pipe, more, part });
            }
        }
        None
    }
}
