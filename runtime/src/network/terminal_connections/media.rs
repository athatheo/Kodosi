#[cfg(feature = "host")]
mod send;

use std::time::{Duration, Instant};

use bytes::Bytes;
use stream::media;
use tokio::{sync::mpsc, time::MissedTickBehavior};
use tokio_util::task::AbortOnDropHandle;

#[cfg(feature = "host")]
pub(super) use send::Flow;

use super::peers::Media;

const GREET_EVERY: Duration = Duration::from_millis(200);

pub(super) fn receive(
    media: &Media,
    flow: u16,
    frames: mpsc::Sender<Vec<u8>>,
) -> Option<AbortOnDropHandle<()>> {
    let shards = media.view(flow)?;
    let task = tokio::spawn(unpack(media.clone(), flow, shards, frames));
    Some(AbortOnDropHandle::new(task))
}

async fn unpack(
    media: Media,
    flow: u16,
    mut shards: mpsc::Receiver<Bytes>,
    frames: mpsc::Sender<Vec<u8>>,
) {
    let mut unpacker = media::Unpacker::new(flow);
    let greeting = media::greeting(flow);
    media.report(greeting.clone());
    let mut greeted_at = Instant::now();
    let mut heard = false;
    let mut tick = tokio::time::interval(media::REPORT_EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let ticking = !heard || !unpacker.idle();
        let handed = tokio::select! {
            shard = shards.recv() => {
                let Some(shard) = shard else { return };
                if shard.first() == Some(&media::SOUND) {
                    // Never let a stopped audio consumer hold video reports.
                    if let Some(packet) = media::take_sound(flow, &shard)
                        && frames.max_capacity() - frames.capacity() < stream::sound::MAX_QUEUED
                    {
                        drop(frames.try_send(packet.into()));
                    }
                    continue;
                }
                if !ticking {
                    tick.reset();
                }
                heard = true;
                unpacker.shard(&shard, Instant::now())
            }
            _ = tick.tick(), if ticking => {
                let now = Instant::now();
                if !heard && now.saturating_duration_since(greeted_at) >= GREET_EVERY {
                    media.report(greeting.clone());
                    greeted_at = now;
                }
                let (handed, report) = unpacker.tick(now, media.rtt(), media.datagram_bytes());
                if let Some(report) = report {
                    media.report(report);
                }
                handed
            }
        };
        for frame in handed {
            if frames.send(frame.into()).await.is_err() {
                return;
            }
        }
    }
}
