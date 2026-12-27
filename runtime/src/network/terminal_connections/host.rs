//! What a view of a session of this computer gets, and what it asks.

use std::time::Duration;

use bytes::Bytes;
use futures_util::{StreamExt as _, future::BoxFuture, stream::FuturesUnordered};
use serde_json::Value;
use tokio::{
    sync::{broadcast, mpsc, oneshot, watch},
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    CHANNEL_SILENCE, CONTROL_TIMEOUT,
    channel::{Channel, Transport},
    media,
    pacer::Pacer,
    peers::Media,
    route::Finder,
    traffic::{HostRequest, PublicationOutput, PublishedFrame, TerminalControl},
    wire::{ControlResult, End, Frame},
};
use crate::{
    clock::until,
    network::{CheckpointCut, Error, Result, invalid, unconfirmed, wire},
    pipe::PIPE_QUEUE,
    terminal::{SessionView, TerminalMetadata},
    text::Text,
};

mod admission;
mod feed;
mod files;
mod pipes;
mod publication;
mod typed;

use admission::stay_reachable;
use feed::Feed;
use files::{FileNews, Files};
pub(in crate::network) use publication::Sharing;
pub(crate) use publication::{Publication, spawn_host};
use typed::{LineNews, Lines, Typed};

const HEARTBEAT: Duration = Duration::from_secs(15);
const LATE_HEARTBEATS: u32 = 2;
const SEND_BURST: usize = 4;

type Reply = oneshot::Receiver<std::result::Result<Value, Text>>;
type Controls = FuturesUnordered<BoxFuture<'static, ControlReply>>;

enum ControlReply {
    Result(ControlResult),
    Value(Uuid, Value),
    Read(Uuid, Bytes),
}

struct Controller {
    connection: Uuid,
    authorization: CancellationToken,
}

enum Captured {
    Cut(CheckpointCut),
    Again,
    Ended(End),
}

struct Stream<'a, T> {
    channel: Channel<T>,
    output: PublicationOutput,
    requests: &'a mpsc::Sender<HostRequest>,
    controller: Controller,
    finder: Finder,
    link: watch::Receiver<Option<Media>>,
    pacer: Pacer,
    heard: Instant,
    heartbeat: u32,
    feed: Feed,
    /// How many frames of the terminal went out since the last one of the canvas.
    terminal_run: usize,
    metadata: Option<TerminalMetadata>,
    shown: SessionView,
    typed: Typed,
    controls: Controls,
    pipes: pipes::Pipes,
    files: Files,
}

enum Skip {
    Reached,
    Lost,
    Ended(End),
}

impl<'a, T: Transport> Stream<'a, T> {
    fn new(
        channel: Channel<T>,
        output: PublicationOutput,
        requests: &'a mpsc::Sender<HostRequest>,
        controller: Controller,
        finder: Finder,
        link: watch::Receiver<Option<Media>>,
        typed: Typed,
        terminal: bool,
    ) -> Self {
        Self {
            channel,
            output,
            requests,
            controller,
            finder,
            link,
            pacer: Pacer::default(),
            heard: Instant::now(),
            heartbeat: 0,
            feed: Feed::new(terminal),
            terminal_run: 0,
            metadata: None,
            shown: SessionView::default(),
            typed,
            controls: Controls::new(),
            pipes: pipes::Pipes::default(),
            files: Files::default(),
        }
    }

    async fn send(&mut self, frame: &Frame) -> Result<usize> {
        let size = self.channel.queue(frame.encode()?)?;
        if frame.carries_output() {
            self.pacer.sent(size as u64, Instant::now());
        }
        if matches!(frame, Frame::Keyframe { .. }) {
            self.pacer.bulk();
        }
        while let Some(incoming) = self.channel.flush_or_receive().await? {
            self.received(incoming).await?;
        }
        Ok(size)
    }

    async fn serve(&mut self) -> Result<()> {
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut metadata = tokio::time::interval(Duration::from_secs(1));
        metadata.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let mut remaining = SEND_BURST;
            if let Some(end) = self.send_ready(&mut remaining).await? {
                self.channel.send(&Frame::End(end)).await?;
                return Ok(());
            }
            let switching = self
                .metadata
                .as_ref()
                .is_some_and(|next| next.view() != self.shown);
            let snapshot = self.snapshot_at().filter(|_| self.pacer.in_transit() == 0);
            tokio::select! {
                biased;
                () = self.controller.authorization.cancelled() => return Ok(()),
                Ok(()) = self.link.changed() => self.pipes.relink(self.link.borrow_and_update().as_ref()),
                news = self.typed.next() => match news? {
                    LineNews::Has(offset) => {
                        self.send(&Frame::Typed { offset }).await?;
                    }
                    LineNews::Confirmed(offset) => {
                        self.send(&Frame::InputAck { offset }).await?;
                    }
                    LineNews::Replaced => return Ok(()),
                },
                Some(answer) = self.controls.next(), if !self.controls.is_empty() => {
                    match answer {
                        ControlReply::Result(result) => {
                            self.send(&Frame::ControlResult(result)).await?;
                        }
                        ControlReply::Value(request_id, value) => {
                            self.send(&Frame::ControlValue { request_id, value }).await?;
                        }
                        ControlReply::Read(id, data) => self.pipes.answers.push_back((id, data)),
                    }
                }
                Some(frame) = self.finder.next() => {
                    self.send(&frame).await?;
                }
                news = self.files.next() => match news {
                    FileNews::Arrival(arrival) => {
                        self.send(&Frame::FileArrival(arrival)).await?;
                    }
                    FileNews::Answer(answer) => self.file_answered(answer).await?,
                },
                _ = heartbeat.tick() => {
                    if self.heard.elapsed() >= CHANNEL_SILENCE {
                        return Err(invalid("The viewer did not answer."));
                    }
                    self.heartbeat = self.heartbeat.wrapping_add(1);
                    self.send(&Frame::Heartbeat { number: self.heartbeat, next_sequence: self.feed.next_sequence() }).await?;
                }
                () = async {
                    if !switching {
                        metadata.tick().await;
                    }
                }, if self.metadata.is_some() && self.feed.is_live() => {
                    if let Some(current) = self.metadata.take() {
                        self.shown = current.view();
                        self.send(&Frame::Metadata(current)).await?;
                        if switching {
                            metadata.reset();
                        }
                    }
                }
                frame = self.channel.receive() => match frame? {
                    Some((frame, _)) => self.received(frame).await?,
                    None => return Err(Error::Closed),
                },
                () = std::future::ready(()), if remaining == 0 => continue,
                published = self.output.recv() => {
                    if let Some(end) = self.take_output(published) {
                        self.drain().await?;
                        self.channel.send(&Frame::End(end)).await?;
                        return Ok(());
                    }
                }
                () = self.pipes.read(), if self.pipes.listening() => {}
                () = until(snapshot) => {}
            }
        }
    }

    /// Takes what the session said, and what else of it waits already.
    fn take_output(
        &mut self,
        mut published: std::result::Result<PublishedFrame, broadcast::error::RecvError>,
    ) -> Option<End> {
        use broadcast::error::{RecvError, TryRecvError};
        for _ in 1..wire::RAW_BATCH_LIMIT {
            let end = self.published(published);
            if end.is_some() {
                return end;
            }
            published = match self.output.try_recv() {
                Ok(frame) => Ok(frame),
                Err(TryRecvError::Lagged(missed)) => Err(RecvError::Lagged(missed)),
                Err(TryRecvError::Closed) => Err(RecvError::Closed),
                Err(TryRecvError::Empty) => return None,
            };
        }
        self.published(published)
    }

    fn snapshot_at(&self) -> Option<Instant> {
        self.feed.snapshot_at(!self.output.is_empty())
    }

    async fn send_ready(&mut self, remaining: &mut usize) -> Result<Option<End>> {
        while *remaining > 0 && !self.link.has_changed().unwrap_or(false) {
            if self.snapshot_at().is_some_and(|at| at <= Instant::now()) {
                if self.pacer.in_transit() != 0 {
                    self.pacer.blocked();
                    break;
                }
                self.pacer.idle();
                if let Some(end) = self.capture().await? {
                    return Ok(Some(end));
                }
                if !self.feed.is_live() {
                    break;
                }
                continue;
            }

            let terminal = self.feed.has_more();
            let canvas_turn = self.terminal_run >= SEND_BURST - 1;
            if !terminal && self.feed.is_live() && !canvas_turn && !self.output.is_empty() {
                break;
            }
            let canvas = !self.feed.sends_whole_screen()
                && (!terminal || canvas_turn)
                && self.pipes.pending();
            if !terminal && !canvas {
                if self.feed.is_live() && self.output.is_empty() {
                    self.pacer.idle();
                }
                break;
            }
            if !self.pacer.project() {
                break;
            }
            let typing = self.typed.is_going_on();
            let frame = if canvas
                && self
                    .pacer
                    .canvas_ready(typing, !self.pipes.answers.is_empty())
            {
                self.terminal_run = 0;
                self.pipes.take()
            } else if terminal {
                self.terminal_run = self.terminal_run.saturating_add(1);
                self.feed.next_frame(self.window())
            } else {
                break;
            };
            let Some(frame) = frame else { break };
            self.send(&frame).await?;
            *remaining -= 1;
        }
        Ok(None)
    }

    async fn cut(&mut self, full: bool) -> Result<Captured> {
        let marker = Uuid::now_v7();
        let (reply, response) = oneshot::channel();
        let request = HostRequest::Bootstrap {
            request_id: marker,
            history: full,
            image_data_bytes: self.pacer.image_data_bytes(),
            reply,
        };
        if self.requests.try_send(request).is_err() {
            return Ok(Captured::Again);
        }
        let response = tokio::time::timeout(Duration::from_secs(5), response);
        tokio::pin!(response);
        let cut = loop {
            tokio::select! {
                biased;
                result = &mut response => match result {
                    Ok(Ok(Ok(cut))) => break cut,
                    Ok(Ok(Err(reason))) => {
                        tracing::warn!(%reason, "a terminal snapshot for a viewer failed; it will be tried again");
                        return Ok(Captured::Again);
                    }
                    _ => return Ok(Captured::Again),
                },
                incoming = self.channel.receive() => {
                    let (frame, _) = incoming?.ok_or(Error::Closed)?;
                    self.received(frame).await?;
                }
            }
        };
        Ok(match self.skip(marker) {
            Skip::Reached => Captured::Cut(cut),
            Skip::Lost => Captured::Again,
            Skip::Ended(end) => Captured::Ended(end),
        })
    }

    async fn capture(&mut self) -> Result<Option<End>> {
        let full = self.feed.starts_snapshot(self.window());
        let cut = match self.cut(full).await? {
            Captured::Cut(cut) => cut,
            Captured::Again => return Ok(None),
            Captured::Ended(end) => return Ok(Some(end)),
        };
        self.feed.restarts(&cut, full)?;
        self.metadata = None;
        self.shown = cut
            .checkpoint
            .metadata
            .as_deref()
            .map_or_default(TerminalMetadata::view);
        Ok(None)
    }

    fn skip(&mut self, marker: Uuid) -> Skip {
        loop {
            match self.output.try_recv() {
                Ok(PublishedFrame::BootstrapBarrier { request_id }) if request_id == marker => {
                    return Skip::Reached;
                }
                Ok(PublishedFrame::Closed {
                    reason,
                    final_sequence,
                }) => {
                    return Skip::Ended(End {
                        final_sequence,
                        reason,
                    });
                }
                Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(_) => return Skip::Lost,
            }
        }
    }

    fn window(&self) -> usize {
        usize::try_from(self.pacer.window()).unwrap_or(usize::MAX)
    }

    fn published(
        &mut self,
        published: std::result::Result<PublishedFrame, broadcast::error::RecvError>,
    ) -> Option<End> {
        match published {
            Ok(PublishedFrame::Metadata(current)) => self.metadata = Some(current),
            Ok(PublishedFrame::BootstrapBarrier { .. }) => {}
            Ok(PublishedFrame::Raw { sequence, bytes }) => {
                self.feed.output(sequence, bytes, self.window());
            }
            Ok(PublishedFrame::Resize(resize)) => self.feed.resized(resize, self.window()),
            Ok(PublishedFrame::Closed {
                reason,
                final_sequence,
            }) => {
                return Some(End {
                    final_sequence,
                    reason,
                });
            }
            Err(broadcast::error::RecvError::Lagged(_)) => self.feed.falls_behind(),
            Err(broadcast::error::RecvError::Closed) => {
                return Some(End {
                    final_sequence: self.feed.next_sequence(),
                    reason: text!("The session closed."),
                });
            }
        }
        None
    }

    async fn drain(&mut self) -> Result<()> {
        while let Some(frame) = self.feed.next_frame(self.window()) {
            self.channel.send(&frame).await?;
        }
        Ok(())
    }

    async fn received(&mut self, frame: Frame) -> Result<()> {
        self.heard = Instant::now();
        match frame {
            Frame::Ack { received } => self.pacer.acknowledge(received, Instant::now())?,
            Frame::Refresh => self.feed.refresh()?,
            Frame::Typing { line } => self.typed.carries(line)?,
            Frame::Input {
                offset,
                heartbeat,
                bytes,
            } => {
                self.typed.check(offset).await?;
                if self.heartbeat.wrapping_sub(heartbeat) > LATE_HEARTBEATS {
                    return Err(Error::Text(text!(
                        "Your input reached the session too late. The computer ignored it."
                    )));
                }
                let length = bytes.len() as u64;
                let bytes = bytes.into();
                let answer = self.submit(TerminalControl::Input { bytes }).await?;
                self.typed.sent(length, answer);
            }
            Frame::Control {
                request_id,
                control,
            } => self.take_control(request_id, control).await?,
            Frame::PipeOpen { pipe, key, name } => {
                let media = self.link.borrow();
                self.pipes.open(
                    pipe,
                    key,
                    name,
                    self.controller.connection,
                    self.requests,
                    media.as_ref().filter(|_| !media.has_changed()),
                );
            }
            Frame::PipeData { pipe, more, part } => self.pipes.accept(pipe, more, part)?,
            Frame::PipeClose { pipe } => self.pipes.close(pipe),
            frame @ Frame::PathOffer { .. } => self.finder.heard(frame),
            Frame::File(offer) => self.offered(offer).await?,
            Frame::FilePart { id, offset, bytes } => self.part(id, offset, &bytes).await?,
            _ => return Err(invalid("Unsupported terminal viewer frame.")),
        }
        Ok(())
    }

    async fn take_control(&mut self, request_id: Uuid, control: TerminalControl) -> Result<()> {
        if self.controls.len() + self.pipes.answers.len() >= 64 {
            return Err(Error::Busy);
        }
        let answers = matches!(
            control,
            TerminalControl::Canvas { .. } | TerminalControl::Paste { .. }
        );
        let read = matches!(
            control,
            TerminalControl::Canvas {
                request: crate::canvas::CanvasRequest::Read { .. }
            }
        );
        let response = self.submit(control).await?;
        let authorization = self.controller.authorization.clone();
        self.controls.push(Box::pin(async move {
            let confirmed = authorization
                .run_until_cancelled(tokio::time::timeout(CONTROL_TIMEOUT, response))
                .await;
            let result = match confirmed {
                None => Err(text!(
                    "This connection to the session is no longer authorized."
                )),
                Some(Ok(Ok(result))) => result,
                Some(_) => Err(unconfirmed()),
            };
            let message = match result {
                Ok(value) if read => match wire::pack_canvas_read(&value) {
                    Ok(body) => return ControlReply::Read(request_id, body),
                    Err(_) => Some(text!("The answer does not fit one message.")),
                },
                Ok(value) if answers && wire::answer_fits(&value) => {
                    return ControlReply::Value(request_id, value);
                }
                Ok(_) if answers => Some(text!("The answer does not fit one message.")),
                result => result.err(),
            };
            ControlReply::Result(ControlResult {
                request_id,
                accepted: message.is_none(),
                message,
            })
        }));
        Ok(())
    }

    async fn submit(&mut self, control: TerminalControl) -> Result<Reply> {
        ask(self.requests, |reply| HostRequest::Control {
            connection_id: self.controller.connection,
            control,
            authorization: self.controller.authorization.clone(),
            reply,
        })
        .await
    }
}

/// Hands the session a request, which it has to take soon.
async fn ask<T>(
    requests: &mpsc::Sender<HostRequest>,
    request: impl FnOnce(oneshot::Sender<T>) -> HostRequest,
) -> Result<oneshot::Receiver<T>> {
    let (reply, answer) = oneshot::channel();
    tokio::time::timeout(Duration::from_secs(5), requests.send(request(reply)))
        .await
        .map_err(|_| Error::Busy)?
        .map_err(|_| Error::Closed)?;
    Ok(answer)
}

#[cfg(test)]
mod tests;
