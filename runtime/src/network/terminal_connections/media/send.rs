use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use futures_util::FutureExt as _;
use serde::Serialize;
use stream::{media, viewer};
use tokio::{sync::mpsc, time::Instant};

use super::super::peers::Media;

const RATE_EVERY: Duration = Duration::from_millis(250);
const RATE_CHANGE: f64 = 0.05;
const WAITING_FRAMES: usize = 4;
// 96 kbit/s Opus and 100 datagram headers per second, with a small margin.
const SOUND_RATE: u64 = 144_000;
// About two seconds at 60 Hz. A blocked feedback pipe falls back to
// reliable delivery instead of retaining an unbounded list of losses.
const WAITING_LOSSES: usize = 128;
const LONGEST_PERIOD: Duration = Duration::from_millis(100);

pub(crate) struct Flow {
    pub(crate) number: u16,
    frames: mpsc::Sender<Bytes>,
    sound: mpsc::Sender<(Instant, Bytes)>,
    unsent: mpsc::Sender<u32>,
    ready: Arc<AtomicBool>,
}

impl Flow {
    pub(crate) fn start(media: &Media, document: mpsc::Sender<Vec<u8>>) -> Option<Self> {
        let (number, reports) = media.host()?;
        let (frames, waiting) = mpsc::channel(WAITING_FRAMES);
        let (sound, audio) = mpsc::channel(3);
        let (unsent, dropped) = mpsc::channel(WAITING_LOSSES);
        let ready = Arc::new(AtomicBool::new(false));
        let pipes = Pipes {
            frames: waiting,
            sound: audio,
            reports,
            dropped,
            document,
        };
        tokio::spawn(send(media.clone(), number, pipes, Arc::clone(&ready)));
        Some(Self {
            number,
            frames,
            sound,
            unsent,
            ready,
        })
    }

    pub(crate) fn take(&self, message: Vec<u8>) -> Result<(), Vec<u8>> {
        if !self.ready.load(Ordering::Acquire) {
            return Err(message);
        }
        if message.first() == Some(&viewer::SOUND) {
            let packet = media::sound(self.number, &message);
            drop(self.sound.try_send((Instant::now(), packet)));
            return Ok(());
        }
        if message.first() != Some(&viewer::FRAME) {
            return Err(message);
        }
        let id = media::frame_id(&message);
        match self.frames.try_send(Bytes::from(message)) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(frame)) => match id {
                Some(id) if self.unsent.try_send(id).is_err() => Err(frame.into()),
                _ => Ok(()),
            },
            Err(mpsc::error::TrySendError::Closed(frame)) => Err(frame.into()),
        }
    }
}

struct Pipes {
    frames: mpsc::Receiver<Bytes>,
    sound: mpsc::Receiver<(Instant, Bytes)>,
    reports: mpsc::Receiver<Bytes>,
    dropped: mpsc::Receiver<u32>,
    document: mpsc::Sender<Vec<u8>>,
}

#[derive(Serialize)]
struct Rate {
    #[serde(rename = "type")]
    kind: &'static str,
    bitrate: u64,
}

#[derive(Serialize)]
struct Lost {
    #[serde(rename = "type")]
    kind: &'static str,
    frame: u32,
}

async fn send(media: Media, number: u16, mut pipes: Pipes, ready: Arc<AtomicBool>) {
    let mut packer = media::Packer::new(number);
    let mut owed = VecDeque::new();
    send_frames(&media, &mut packer, &mut pipes, &mut owed, &ready).await;
    ready.store(false, Ordering::Release);
    pipes.frames.close();
    pipes.dropped.close();
    owed.extend(packer.end());
    while let Ok(frame) = pipes.frames.try_recv() {
        owed.extend(media::frame_id(&frame));
    }
    while let Ok(id) = pipes.dropped.try_recv() {
        owed.push_back(id);
    }
    for id in owed {
        if pipes.document.send(lost(id)).await.is_err() {
            return;
        }
    }
    drop(pipes.document.send(rate(0).to_vec()).await);
}

fn rate(bitrate: u64) -> Bytes {
    viewer::json(&Rate {
        kind: "rate",
        bitrate,
    })
}

fn lost(id: u32) -> Vec<u8> {
    viewer::json(&Lost {
        kind: "lost",
        frame: id,
    })
    .to_vec()
}

fn rate_due(before: u64, share: u64, elapsed: Duration) -> bool {
    // Preserve the raw transport estimate for congestion control. Changes
    // beyond the encoder's range need only the periodic refresh.
    elapsed >= RATE_EVERY
        || (before.abs_diff(share) as f64 > RATE_CHANGE * before as f64
            && stream::Flow::encoder_bitrate(share) != stream::Flow::encoder_bitrate(before))
}

async fn when_room(media: &Media, shard: Option<Bytes>) -> bool {
    match shard {
        Some(shard) => media.send_when_room(shard).await,
        None => std::future::pending().await,
    }
}

async fn send_frames(
    media: &Media,
    packer: &mut media::Packer,
    pipes: &mut Pipes,
    owed: &mut VecDeque<u32>,
    ready: &AtomicBool,
) {
    let mut target = media::Target::default();
    let mut told: Option<(u64, Instant)> = None;
    let mut last_frame: Option<Instant> = None;
    let mut last_sound = None;
    let mut period = Duration::from_millis(16);
    loop {
        let now = Instant::now();
        let waiting = loop {
            let Some(shard) = packer.next(now.into_std()) else {
                break None;
            };
            match media.send_when_room(shard.clone()).now_or_never() {
                Some(true) => packer.sent(now.into_std()),
                Some(false) => return,
                None => break Some(shard),
            }
        };
        let wake = packer.wake().map_or(now + RATE_EVERY, |at| {
            Instant::from_std(at).min(now + RATE_EVERY)
        });
        tokio::select! {
            Some((at, packet)) = pipes.sound.recv() => {
                if at.elapsed() <= Duration::from_millis(30) {
                    last_sound = Some(at);
                    // Let the decoder conceal a loss if the datagram queue is
                    // full. Never evict a video shard or wait on a late packet.
                    let _ = media.send_when_room(packet).now_or_never();
                }
            }
            frame = pipes.frames.recv() => {
                let Some(frame) = frame else { return };
                let now = Instant::now();
                if let Some(last) = last_frame.replace(now) {
                    period = now.saturating_duration_since(last).min(LONGEST_PERIOD);
                }
                let bitrate = told.map_or(0.0, |(bitrate, _)| bitrate as f64);
                target.frame(frame.len(), packer.waited(now.into_std()), period, bitrate);
                packer.pack(&frame, media.datagram_bytes(), media.link(), now.into_std());
            }
            report = pipes.reports.recv() => {
                let Some(report) = report else { return };
                let now = Instant::now();
                ready.store(true, Ordering::Release);
                packer.report(&report, now.into_std(), media.rtt());
            }
            sent = when_room(media, waiting) => {
                if !sent {
                    return;
                }
                packer.sent(Instant::now().into_std());
            }
            Some(id) = pipes.dropped.recv() => owed.push_back(id),
            room = pipes.document.reserve(), if !owed.is_empty() => {
                let Ok(room) = room else { return };
                if let Some(id) = owed.pop_front() {
                    room.send(lost(id));
                }
            }
            () = tokio::time::sleep_until(wake) => {}
        }
        owed.extend(packer.lost());
        if owed.len() >= WAITING_LOSSES {
            return;
        }
        let now = Instant::now();
        if ready.load(Ordering::Acquire)
            && let Some(carried) = media.carried().filter(|carried| *carried > 0)
        {
            let share = target.bitrate(carried) / u64::try_from(media.hosted().max(1)).unwrap_or(1);
            let share = if last_sound.is_some_and(|at| now - at < RATE_EVERY) {
                share.saturating_sub(SOUND_RATE)
            } else {
                share
            }
            .max(1);
            let due = told.is_none_or(|(before, at)| rate_due(before, share, now - at));
            if due && pipes.document.try_send(rate(share).to_vec()).is_ok() {
                told = Some((share, now));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_reports_follow_the_encoder_range_and_refresh_idle_viewers() {
        let soon = RATE_EVERY - Duration::from_millis(1);
        assert!(!rate_due(100_000_000, 70_000_000, soon));
        assert!(!rate_due(40_000_000, 80_000_000, soon));
        assert!(!rate_due(150_000, 200_000, soon));
        assert!(!rate_due(10_000_000, 9_500_000, soon));
        assert!(rate_due(10_000_000, 9_499_999, soon));
        assert!(rate_due(90_000_000, 39_999_999, soon));
        assert!(rate_due(150_000, 300_000, soon));
        assert!(rate_due(80_000_000, 80_000_000, RATE_EVERY));
    }

    #[test]
    fn a_full_loss_queue_keeps_the_original_frame_for_reliable_delivery() {
        let (frames, _held) = mpsc::channel(1);
        let (unsent, mut lost) = mpsc::channel(1);
        let flow = Flow {
            number: 1,
            frames,
            sound: mpsc::channel(1).0,
            unsent,
            ready: Arc::new(AtomicBool::new(true)),
        };
        let frame = |id: u32| {
            let mut message = vec![viewer::FRAME];
            message.extend_from_slice(&id.to_be_bytes());
            message.resize(32, 0);
            message
        };
        assert!(flow.take(frame(1)).is_ok());
        assert!(flow.take(frame(2)).is_ok());
        assert_eq!(flow.take(frame(3)), Err(frame(3)));
        assert_eq!(
            lost.try_recv().unwrap(),
            media::frame_id(&frame(2)).unwrap()
        );
    }
}
