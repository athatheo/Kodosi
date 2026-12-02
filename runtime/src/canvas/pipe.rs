use std::future::Future;

use bytes::Bytes;
use tokio::sync::mpsc;

use super::{PIPE_QUEUE, PipeEnds};

pub(super) trait Viewed: Send + 'static {
    fn send(&self, message: &[u8]) -> impl Future<Output = bool> + Send;
    fn receive(&mut self) -> impl Future<Output = Option<Bytes>> + Send;
}

pub(super) fn carry(mut viewed: impl Viewed) -> PipeEnds {
    let (sender, mut from_view) = mpsc::channel::<Vec<u8>>(PIPE_QUEUE);
    let (to_view, receiver) = mpsc::channel(PIPE_QUEUE);
    tokio::spawn(async move {
        let mut waiting: Option<Vec<u8>> = None;
        loop {
            tokio::select! {
                message = from_view.recv() => {
                    let Some(message) = message else { break };
                    if !viewed.send(&message).await {
                        break;
                    }
                }
                room = to_view.reserve(), if waiting.is_some() => {
                    let Ok(room) = room else { break };
                    if let Some(message) = waiting.take() {
                        room.send(message);
                    }
                }
                message = viewed.receive(), if waiting.is_none() => {
                    let Some(message) = message else { break };
                    match to_view.try_send(message.to_vec()) {
                        Ok(()) => {}
                        Err(mpsc::error::TrySendError::Full(message)) => waiting = Some(message),
                        Err(mpsc::error::TrySendError::Closed(_)) => break,
                    }
                }
            }
        }
    });
    PipeEnds { sender, receiver }
}
