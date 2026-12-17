use bytes::Bytes;
use tokio::time::{Instant, MissedTickBehavior};

use super::*;
use crate::{
    canvas::PipeEnds,
    desktop::{Listener, WindowLink},
    network::terminal_connections::{channel::Transport, pipe},
};

const KEY: &str = "window.v1";
const SILENCE: Duration = Duration::from_secs(6);
const TRUST_CHECK: Duration = Duration::from_mins(5);
const MAX_PACKET: usize = 12 * 1024 * 1024;

impl BackendClient {
    pub(crate) fn listen_for_windows(&self, listener: Listener) {
        let _already_set = self.inner.calls.windows.set(listener);
    }

    pub(crate) async fn window_link(
        &self,
        device: &str,
        open: WindowLink,
        end: CancellationToken,
    ) -> Result<PipeEnds> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        let pipe = Uuid::now_v7();
        let mut channel = connect(self, &credentials, device).await?;
        channel
            .send(&Frame::PipeOpen {
                pipe,
                key: KEY.into(),
                name: serde_json::to_string(&open)?,
            })
            .await?;
        let (sender, outgoing) = mpsc::channel(8);
        let (incoming, receiver) = mpsc::channel(8);
        let ends = PipeEnds {
            sender: incoming,
            receiver: outgoing,
        };
        let shutdown = self.inner.shutdown.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = shutdown.cancelled() => (),
                () = credentials.cancel.cancelled() => (),
                () = end.cancelled() => (),
                _ = carry(&mut channel, pipe, ends) => (),
            }
        });
        Ok(PipeEnds { sender, receiver })
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn accept(
    network: &BackendClient,
    credentials: &Credentials,
    device: String,
    peer_key: &[u8],
    channel: &mut Channel<Pipe>,
    pipe: Uuid,
    key: &str,
    name: &str,
) -> Result<()> {
    if key != KEY || !credentials.enrolled {
        return Err(Error::Closed);
    }
    let handler = network.inner.calls.windows.get().ok_or(Error::Closed)?;
    let open = serde_json::from_str(name)?;
    let lifetime = CancellationToken::new();
    let _cancel = lifetime.clone().drop_guard();
    let ends = handler
        .accept(device.clone(), open, lifetime.clone())
        .await
        .ok_or(Error::Closed)?;
    let verify = async {
        let mut trust = tokio::time::interval_at(Instant::now() + TRUST_CHECK, TRUST_CHECK);
        trust.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            trust.tick().await;
            match network
                .fetch_identity_with(credentials, &credentials.user_id)
                .await
            {
                Ok(identity)
                    if identity
                        .devices
                        .get(&device)
                        .is_some_and(|cert| cert.sig_public_key == peer_key) => {}
                Err(error) if error.unanswered() => {}
                Ok(_) | Err(_) => return,
            }
        }
    };
    tokio::select! {
        () = credentials.cancel.cancelled() => Err(Error::Stale),
        () = lifetime.cancelled() => Ok(()),
        () = verify => Ok(()),
        result = carry(channel, pipe, ends) => result,
    }
}

async fn carry<T: Transport>(
    channel: &mut Channel<T>,
    pipe: Uuid,
    mut ends: PipeEnds,
) -> Result<()> {
    let mut pending = Bytes::new();
    let mut reading = Vec::new();
    let mut held = None;
    let mut writing = false;
    let mut ping = tokio::time::interval(Duration::from_secs(2));
    ping.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut expires = Instant::now() + SILENCE;
    loop {
        let waits = held.is_some();
        tokio::select! {
            biased;
            () = tokio::time::sleep_until(expires), if !waits => return Err(Error::Timeout),
            () = ends.sender.closed() => return Ok(()),
            room = ends.sender.reserve(), if waits => {
                let (Ok(room), Some(message)) = (room, held.take()) else { return Ok(()) };
                room.send(message);
                expires = Instant::now() + SILENCE;
            }
            frame = async {
                if waits { channel.flush().await.map(|()| None) }
                else if writing { channel.flush_or_receive().await }
                else { channel.receive().await?.map(|(f,_)| Some(f)).ok_or(Error::Closed) }
            }, if !waits || writing => {
                let Some(frame) = frame? else {
                    writing = false;
                    continue;
                };
                expires = Instant::now() + SILENCE;
                match frame {
                    Frame::Heartbeat{..} => (),
                    Frame::PipeData{pipe:id,more,part} if id == pipe && !part.is_empty()
                        && reading.len() + part.len() <= MAX_PACKET => {
                        reading.extend_from_slice(&part);
                        if !more {
                            held = Some(std::mem::take(&mut reading));
                        }
                    }
                    _ => return Err(Error::Closed),
                }
            }
            _ = ping.tick(), if !writing => {
                channel.queue(Frame::Heartbeat {number:0,next_sequence:0}.encode()?)?;
                writing = true;
            }
            () = std::future::ready(()), if !writing && !pending.is_empty() => {
                let (more, part) = pipe::take_part(&mut pending).ok_or(Error::Closed)?;
                channel.queue(Frame::PipeData{pipe, more,part}.encode()?)?;
                writing = true;
            }
            packet = ends.receiver.recv(), if pending.is_empty() && !writing => {
                let Some(packet) = packet else { return Ok(()) };
                if packet.is_empty() || packet.len()>MAX_PACKET { return Err(Error::Closed) }
                pending = packet.into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{identity::keys::DeviceKeys, network::terminal_connections::channel::tests::pair};

    fn ends() -> (PipeEnds, PipeEnds) {
        let (left, a) = mpsc::channel(4);
        let (right, b) = mpsc::channel(4);
        (
            PipeEnds {
                sender: left,
                receiver: b,
            },
            PipeEnds {
                sender: right,
                receiver: a,
            },
        )
    }

    #[tokio::test]
    async fn a_window_channel_reassembles_large_observations_and_dies_with_its_peer() {
        let (mut a, mut b) = pair(
            &DeviceKeys::generate().unwrap(),
            &DeviceKeys::generate().unwrap(),
        )
        .await;
        let (mut first, left) = ends();
        let (mut second, right) = ends();
        let id = Uuid::now_v7();
        let one = tokio::spawn(async move { carry(&mut a, id, left).await });
        let two = tokio::spawn(async move { carry(&mut b, id, right).await });
        let image = vec![9; 700_000];
        first.sender.send(image.clone()).await.unwrap();
        second.sender.send(b"pause".to_vec()).await.unwrap();
        assert_eq!(first.receiver.recv().await.unwrap(), b"pause");
        assert_eq!(second.receiver.recv().await.unwrap(), image);
        drop(first);
        one.await.unwrap().unwrap();
        assert!(second.receiver.recv().await.is_none());
        let _closed = two.await.unwrap();
    }

    #[tokio::test]
    async fn a_slow_reader_holds_the_other_computer_back_and_loses_nothing() {
        let (mut a, mut b) = pair(
            &DeviceKeys::generate().unwrap(),
            &DeviceKeys::generate().unwrap(),
        )
        .await;
        let (source, left) = ends();
        let (mut watcher, right) = ends();
        let id = Uuid::now_v7();
        let links = [
            tokio::spawn(async move { carry(&mut a, id, left).await }),
            tokio::spawn(async move { carry(&mut b, id, right).await }),
        ];
        let frames = tokio::spawn(async move {
            for number in 0..40_u8 {
                source.sender.send(vec![number; 2000]).await.unwrap();
            }
            source
        });
        while watcher.receiver.len() < watcher.receiver.max_capacity() {
            tokio::task::yield_now().await;
        }
        for number in 0..40_u8 {
            assert_eq!(watcher.receiver.recv().await.unwrap(), [number; 2000]);
            tokio::task::yield_now().await;
        }
        assert!(links.iter().all(|link| !link.is_finished()));
        drop(frames.await.unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_stalled_controller_loses_the_link_even_if_output_still_flows() {
        let (mut a, _b) = pair(
            &DeviceKeys::generate().unwrap(),
            &DeviceKeys::generate().unwrap(),
        )
        .await;
        let (_owner, control) = ends();
        assert!(matches!(
            carry(&mut a, Uuid::now_v7(), control).await,
            Err(Error::Timeout)
        ));
    }
}
