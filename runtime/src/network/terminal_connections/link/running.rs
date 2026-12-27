//! The connection to the server while it runs.

use std::{mem::DropGuard, sync::Arc, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc},
};
use tokio_tungstenite::tungstenite::Message;

use super::{Outgoing, SEND, WAKE_CHECK};
use crate::network::{
    BackendClient, Error, Moment, Result,
    http::Credentials,
    invalid,
    terminal_connections::{peers, socket::socket},
    wire,
};

const UNANSWERED: Duration = Duration::from_secs(2);
const WAKE_ANSWER: Duration = Duration::from_secs(5);
const SILENCE: Duration = Duration::from_secs(45);
const WAITING_FRAMES: usize = 256;
const PRESENCE_REFRESH: Duration = Duration::from_secs(crate::limits::PRESENCE_REFRESH_SECONDS);

struct Hearing {
    heard: tokio::time::Instant,
    sent: Option<tokio::time::Instant>,
    answer_by: Option<tokio::time::Instant>,
    checked: Moment,
}

impl Hearing {
    const fn new(now: Moment) -> Self {
        Self {
            heard: now.monotonic,
            sent: None,
            answer_by: None,
            checked: now,
        }
    }

    const fn heard(&mut self, now: tokio::time::Instant) {
        self.heard = now;
        self.sent = None;
        self.answer_by = None;
    }

    fn sent(&mut self, now: tokio::time::Instant) {
        self.sent.get_or_insert(now);
    }

    fn expect(&mut self, now: tokio::time::Instant) {
        self.answer_by.get_or_insert(now + WAKE_ANSWER);
    }

    fn silent(&self, now: tokio::time::Instant) -> bool {
        now.saturating_duration_since(self.heard) > SILENCE
            || self.answer_by.is_some_and(|by| now >= by)
    }

    fn asks(&mut self, now: Moment) -> bool {
        let slept = self.checked.slept_until(now);
        self.checked = now;
        let unanswered = self
            .sent
            .is_some_and(|at| now.monotonic.saturating_duration_since(at) >= UNANSWERED);
        let asks = slept || (unanswered && self.answer_by.is_none());
        if asks {
            self.answer_by.get_or_insert(now.monotonic + WAKE_ANSWER);
        }
        asks
    }
}

pub(crate) async fn run(
    network: &BackendClient,
    credentials: &Credentials,
    notices: &mpsc::UnboundedSender<wire::Notice>,
) -> Result<()> {
    // Another way to the server or a person who asks starts anew, because the old way can lead nowhere.
    let socket = loop {
        tokio::select! {
            socket = socket(network, credentials) => break socket?,
            () = network.link().asked_anew() => {}
        }
    };
    let (mut sink, mut stream) = socket.split();
    let (control, mut controls) = mpsc::unbounded_channel();
    let (frames, mut waiting) = mpsc::channel(WAITING_FRAMES);
    let link = Arc::clone(&network.inner.link);
    let connection = link.connected(Outgoing {
        runtime: Handle::current(),
        control,
        frames,
    });
    let _disconnect = DropGuard::new(connection, |connection| link.disconnected(connection));
    for surface in ["sessions", "friends", "devices", "projects"] {
        drop(notices.send(wire::Notice::Changed(wire::Change::of(surface))));
    }
    let sent = Notify::new();
    let writer = async {
        loop {
            let message = tokio::select! {
                biased;
                Some(message) = controls.recv() => message,
                Some(message) = waiting.recv() => message,
                else => return Err(Error::Closed),
            };
            let frame = matches!(message, Message::Binary(_));
            tokio::time::timeout(SEND, sink.send(message))
                .await
                .map_err(|_| Error::Closed)?
                .map_err(|_| Error::Closed)?;
            if frame {
                sent.notify_one();
            }
        }
    };
    let reader = async {
        let mut heartbeat = tokio::time::interval(Duration::from_secs(20));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut check = tokio::time::interval(WAKE_CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut presence = tokio::time::interval_at(
            tokio::time::Instant::now() + PRESENCE_REFRESH,
            PRESENCE_REFRESH,
        );
        presence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut hearing = Hearing::new(Moment::now());
        let ping = || link.tell(&json!({"type":"ping"}));
        loop {
            tokio::select! {
                _ = heartbeat.tick() => ping(),
                _ = presence.tick() => link.refresh_presence(),
                _ = check.tick() => {
                    let now = Moment::now();
                    if hearing.asks(now) {
                        ping();
                    }
                    if hearing.silent(now.monotonic) {
                        return Err(Error::Closed);
                    }
                }
                () = sent.notified() => hearing.sent(tokio::time::Instant::now()),
                () = link.probed.notified() => {
                    ping();
                    hearing.expect(tokio::time::Instant::now());
                }
                () = network.inner.friends_changed.notified() => drop(notices.send(wire::Notice::Changed(wire::Change::of("friends")))),
                incoming = stream.next() => {
                    let message = incoming.ok_or(Error::Closed)?.map_err(|error| invalid(error.to_string()))?;
                    hearing.heard(tokio::time::Instant::now());
                    receive(network, credentials, notices, message)?;
                }
            }
        }
    };
    tokio::select! {
        result = writer => result,
        result = reader => result,
    }
}

/// Hands on what the server sent.
fn receive(
    network: &BackendClient,
    credentials: &Credentials,
    notices: &mpsc::UnboundedSender<wire::Notice>,
    message: Message,
) -> Result<()> {
    let link = &network.inner.link;
    match message {
        Message::Binary(frame) => link.frame(&frame),
        Message::Text(message) => {
            if message.len() > 16 * 1024 {
                return Err(invalid("Device connection message exceeds its size limit."));
            }
            let value: Value = serde_json::from_str(&message)?;
            if value.get("type").and_then(Value::as_str) == Some("relayed") {
                let (pipe, grant) = peers::Grant::read(&value)?;
                if let Ok(peers) = network.peers(credentials) {
                    peers.relayed(pipe, grant);
                }
            } else if let Some(notice) = link.message(&value)? {
                drop(notices.send(notice));
            }
        }
        Message::Ping(_) | Message::Pong(_) => {}
        Message::Close(_) => return Err(Error::Closed),
        Message::Frame(_) => return Err(invalid("Unexpected device connection payload.")),
    }
    Ok(())
}
