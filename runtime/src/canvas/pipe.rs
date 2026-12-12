use std::future::Future;

use tokio::sync::mpsc;

use super::{PIPE_QUEUE, PipeEnds};

pub(crate) trait Viewed: Send + 'static {
    fn send(&self, message: Vec<u8>) -> impl Future<Output = bool> + Send;
    fn receive(&mut self) -> impl Future<Output = Option<Vec<u8>>> + Send;
}

pub(crate) fn carry(mut viewed: impl Viewed) -> PipeEnds {
    let (sender, mut from_view) = mpsc::channel(PIPE_QUEUE);
    let (to_view, receiver) = mpsc::channel(PIPE_QUEUE);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                message = from_view.recv() => {
                    let Some(message) = message else { break };
                    if !viewed.send(message).await {
                        break;
                    }
                }
                // A full reply queue must never block input. The editor can
                // also close its reader before its last edits reach us.
                reply = async {
                    let room = to_view.reserve().await.ok()?;
                    Some((room, viewed.receive().await))
                }, if !to_view.is_closed() => {
                    if let Some((room, message)) = reply {
                        let Some(message) = message else { break };
                        room.send(message);
                    }
                }
            }
        }
    });
    PipeEnds { sender, receiver }
}
