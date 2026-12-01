use std::{
    mem::DropGuard,
    sync::atomic::{AtomicU64, AtomicUsize},
};

use tokio::sync::watch;

use super::{channel::Transport, *};
use crate::{
    network::{Moment, TerminalStatus},
    protocol::Presence,
};

const SEND: Duration = Duration::from_secs(10);
const PRESENCE_REFRESH: Duration = Duration::from_secs(crate::protocol::PRESENCE_REFRESH_SECONDS);
const WAITING_FRAMES: usize = 256;
const PIPE_WAITING_BYTES: usize = 16 * 1024 * 1024;
const PIPE_ID: usize = 16;
const SILENCE: Duration = Duration::from_secs(45);
const LINK_WAIT: Duration = Duration::from_secs(10);
const WAKE_CHECK: Duration = Duration::from_secs(2);
const WAKE_ANSWER: Duration = Duration::from_secs(5);
const UNANSWERED: Duration = Duration::from_secs(2);

#[cfg_attr(
    not(feature = "host"),
    expect(
        dead_code,
        reason = "only a host registers terminals on the device link"
    )
)]
pub(crate) enum HostEvent {
    Refused(Error),
    AccessChanged,
    Viewer {
        pipe: Pipe,
        user: String,
        device: String,
    },
}

enum Incoming {
    Data(Vec<u8>),
    Closed(Option<Error>),
}

struct Route {
    incoming: mpsc::UnboundedSender<Incoming>,
    waiting: Arc<AtomicUsize>,
}

#[cfg_attr(
    not(feature = "host"),
    expect(
        dead_code,
        reason = "only a host registers terminals on the device link"
    )
)]
struct Hosting {
    registration: Uuid,
    incarnation: Uuid,
    events: mpsc::Sender<HostEvent>,
    announced: bool,
    status: Option<TerminalStatus>,
}

#[derive(Clone)]
struct Outgoing {
    control: mpsc::UnboundedSender<Message>,
    frames: mpsc::Sender<Message>,
}

#[derive(Default)]
struct Shared {
    outgoing: Option<Outgoing>,
    down_since: Option<tokio::time::Instant>,
    routes: BTreeMap<Uuid, Route>,
    hosting: BTreeMap<Uuid, Hosting>,
    presence: Presence,
    #[cfg(feature = "host")]
    callers: Option<mpsc::Sender<Caller>>,
}

#[cfg(feature = "host")]
pub(crate) struct Caller {
    pub(super) pipe: Pipe,
    pub(super) user: String,
    pub(super) device: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    Full,
    Wanted,
    Asked,
    Slept,
}

#[derive(Default)]
pub(crate) struct Link {
    shared: std::sync::Mutex<Shared>,
    changed: Notify,
    reconnected: Notify,
    wanted: Notify,
    asked: Notify,
    probed: Notify,
    background: watch::Sender<bool>,
    connects: AtomicU64,
    ups_and_downs: watch::Sender<()>,
}

#[cfg(feature = "host")]
pub(crate) struct Hosted {
    link: Arc<Link>,
    session: Uuid,
    registration: Uuid,
    pub(super) events: mpsc::Receiver<HostEvent>,
}

#[cfg(feature = "host")]
impl Hosted {
    pub(super) fn share(&self, status: Option<TerminalStatus>) {
        let Ok(mut shared) = self.link.shared.lock() else {
            return;
        };
        let outgoing = shared.outgoing.clone();
        let Some(hosting) = shared
            .hosting
            .get_mut(&self.session)
            .filter(|hosting| hosting.registration == self.registration)
        else {
            return;
        };
        if let Some(outgoing) = outgoing.filter(|_| hosting.announced) {
            drop(outgoing.control.send(status_message(
                self.session,
                hosting.incarnation,
                status.as_ref(),
            )));
        }
        hosting.status = status;
    }
}

#[cfg(feature = "host")]
impl Drop for Hosted {
    fn drop(&mut self) {
        let Ok(mut shared) = self.link.shared.lock() else {
            return;
        };
        if shared
            .hosting
            .get(&self.session)
            .is_some_and(|hosting| hosting.registration == self.registration)
        {
            shared.hosting.remove(&self.session);
            if let Some(outgoing) = &shared.outgoing {
                drop(
                    outgoing
                        .control
                        .send(text(&json!({"type":"unhost","sessionId":self.session}))),
                );
            }
        }
    }
}

pub(crate) struct Pipe {
    id: Uuid,
    link: Arc<Link>,
    frames: mpsc::Sender<Message>,
    incoming: mpsc::UnboundedReceiver<Incoming>,
    waiting: Arc<AtomicUsize>,
}

impl Pipe {
    pub(super) const fn id(&self) -> Uuid {
        self.id
    }
}

impl Transport for Pipe {
    async fn send(&mut self, bytes: Vec<u8>) -> Result<()> {
        let mut frame = Vec::with_capacity(PIPE_ID + bytes.len());
        frame.extend_from_slice(self.id.as_bytes());
        frame.extend_from_slice(&bytes);
        tokio::time::timeout(SEND, self.frames.send(Message::binary(frame)))
            .await
            .map_err(|_| Error::Closed)?
            .map_err(|_| Error::Closed)
    }

    async fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        match self.incoming.recv().await {
            Some(Incoming::Data(bytes)) => {
                self.waiting.fetch_sub(bytes.len(), Ordering::AcqRel);
                Ok(Some(bytes))
            }
            Some(Incoming::Closed(Some(error))) => Err(error),
            Some(Incoming::Closed(None)) | None => Ok(None),
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let open = self
            .link
            .shared
            .lock()
            .is_ok_and(|mut shared| shared.routes.remove(&self.id).is_some());
        if open {
            let (frames, close) = (
                self.frames.clone(),
                text(&json!({"type":"close","pipe":self.id})),
            );
            tokio::spawn(async move {
                let _sent = tokio::time::timeout(SEND, frames.send(close)).await;
            });
        }
    }
}

fn text(value: &Value) -> Message {
    Message::text(value.to_string())
}

fn status_message(session: Uuid, incarnation: Uuid, status: Option<&TerminalStatus>) -> Message {
    text(&json!({"type":"status","sessionId":session,"incarnationId":incarnation,"status":status}))
}

fn presence_message(presence: Presence) -> Message {
    text(&json!({"type":"presence","state":presence}))
}

impl Link {
    #[cfg(feature = "host")]
    pub(crate) fn host(self: &Arc<Self>, session: Uuid, incarnation: Uuid) -> Hosted {
        let (events, received) = mpsc::channel(128);
        let registration = Uuid::now_v7();
        if let Ok(mut shared) = self.shared.lock() {
            shared.hosting.insert(
                session,
                Hosting {
                    registration,
                    incarnation,
                    events,
                    announced: false,
                    status: None,
                },
            );
        }
        self.changed.notify_one();
        Hosted {
            link: Arc::clone(self),
            session,
            registration,
            events: received,
        }
    }

    pub(crate) async fn open(self: &Arc<Self>, session: Uuid, incarnation: Uuid) -> Result<Pipe> {
        self.until_connected().await;
        self.request(
            |id| json!({"type":"open","pipe":id,"sessionId":session,"incarnationId":incarnation}),
        )
    }

    /// Asks the server for its UDP relay between this device and the other end of `pipe`.
    pub(super) fn relay(&self, pipe: Uuid) {
        if let Ok(shared) = self.shared.lock()
            && let Some(outgoing) = &shared.outgoing
        {
            drop(
                outgoing
                    .control
                    .send(text(&json!({"type":"relay","pipe":pipe}))),
            );
        }
    }

    pub(crate) async fn call(self: &Arc<Self>, device: &str) -> Result<Pipe> {
        self.until_connected().await;
        self.request(|id| json!({"type":"call","pipe":id,"deviceId":device}))
    }

    async fn until_connected(&self) {
        let deadline = tokio::time::Instant::now() + LINK_WAIT;
        loop {
            let reconnected = self.reconnected.notified();
            tokio::pin!(reconnected);
            reconnected.as_mut().enable();
            if self
                .shared
                .lock()
                .is_ok_and(|shared| shared.outgoing.is_some())
            {
                return;
            }
            self.wanted.notify_one();
            if tokio::time::timeout_at(deadline, reconnected)
                .await
                .is_err()
            {
                return;
            }
        }
    }

    /// Wakes early if the machine sleeps, since monotonic timers pause while suspended.
    pub(crate) async fn wait_to_reconnect(&self, delay: Duration, hurry: bool) -> Wait {
        let started = Moment::now();
        let mut check = tokio::time::interval(WAKE_CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let full = tokio::time::sleep(delay);
        tokio::pin!(full);
        loop {
            tokio::select! {
                () = &mut full => return Wait::Full,
                () = self.asked.notified() => return Wait::Asked,
                () = self.wanted.notified(), if hurry => return Wait::Wanted,
                _ = check.tick() => {
                    if started.slept_until(Moment::now()) {
                        return Wait::Slept;
                    }
                }
            }
        }
    }

    pub(crate) fn retry_now(&self) {
        self.asked.notify_one();
    }

    pub(crate) fn probe(&self) {
        self.probed.notify_one();
    }

    pub(crate) fn set_background(&self, background: bool) {
        self.background
            .send_if_modified(|kept| std::mem::replace(kept, background) != background);
    }

    pub(crate) fn in_background(&self) -> bool {
        *self.background.borrow()
    }

    pub(crate) async fn until_background(&self, background: bool) {
        drop(
            self.background
                .subscribe()
                .wait_for(|kept| *kept == background)
                .await,
        );
    }

    pub(crate) async fn until_down(&self) {
        let mut changes = self.ups_and_downs.subscribe();
        while self
            .shared
            .lock()
            .is_ok_and(|shared| shared.outgoing.is_some())
        {
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    pub(crate) fn present(&self, presence: Presence) {
        let presence = match presence {
            Presence::Idle => Presence::Away,
            presence => presence,
        };
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        if std::mem::replace(&mut shared.presence, presence) == presence {
            return;
        }
        if let Some(outgoing) = &shared.outgoing {
            drop(outgoing.control.send(presence_message(presence)));
        }
    }

    /// Re-sends non-away presence before the server's presence TTL expires.
    fn refresh_presence(&self) {
        if let Ok(shared) = self.shared.lock()
            && shared.presence != Presence::Away
            && let Some(outgoing) = &shared.outgoing
        {
            drop(outgoing.control.send(presence_message(shared.presence)));
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn take_calls(&self, callers: mpsc::Sender<Caller>) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.callers = Some(callers);
        }
    }

    fn request(self: &Arc<Self>, message: impl FnOnce(Uuid) -> Value) -> Result<Pipe> {
        let id = Uuid::now_v7();
        let mut shared = self.shared.lock().map_err(|_| Error::Closed)?;
        let outgoing = shared
            .outgoing
            .clone()
            .ok_or_else(|| Error::Text(text!("Kodosi could not reach the connection service.")))?;
        let pipe = self.route(&mut shared, id, &outgoing);
        drop(shared);
        outgoing
            .control
            .send(text(&message(id)))
            .map_err(|_| Error::Closed)?;
        Ok(pipe)
    }

    fn route(self: &Arc<Self>, shared: &mut Shared, id: Uuid, outgoing: &Outgoing) -> Pipe {
        let (incoming, received) = mpsc::unbounded_channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        shared.routes.insert(
            id,
            Route {
                incoming,
                waiting: Arc::clone(&waiting),
            },
        );
        Pipe {
            id,
            link: Arc::clone(self),
            frames: outgoing.frames.clone(),
            incoming: received,
            waiting,
        }
    }

    fn connected(&self, outgoing: Outgoing) {
        if let Ok(mut shared) = self.shared.lock() {
            drop(outgoing.control.send(presence_message(shared.presence)));
            shared.outgoing = Some(outgoing);
            shared.down_since = None;
            for hosting in shared.hosting.values_mut() {
                hosting.announced = false;
            }
        }
        self.connects.fetch_add(1, Ordering::AcqRel);
        self.reconnected.notify_waiters();
        self.ups_and_downs.send_replace(());
        self.announce();
    }

    pub(crate) fn connects(&self) -> u64 {
        self.connects.load(Ordering::Acquire)
    }

    pub(crate) fn ups_and_downs(&self) -> watch::Receiver<()> {
        self.ups_and_downs.subscribe()
    }

    pub(crate) fn start_wanting(&self) {
        if let Ok(mut shared) = self.shared.lock()
            && shared.outgoing.is_none()
            && shared.down_since.is_none()
        {
            shared.down_since = Some(tokio::time::Instant::now());
            self.ups_and_downs.send_replace(());
        }
    }

    pub(crate) fn stop_wanting(&self) {
        if let Ok(mut shared) = self.shared.lock()
            && shared.down_since.take().is_some()
        {
            self.ups_and_downs.send_replace(());
        }
    }

    pub(crate) fn down_since(&self) -> Option<tokio::time::Instant> {
        self.shared.lock().ok()?.down_since
    }

    #[cfg(test)]
    pub(crate) fn note_connected(&self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.down_since = None;
        }
        self.connects.fetch_add(1, Ordering::AcqRel);
        self.ups_and_downs.send_replace(());
    }

    fn disconnected(&self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.outgoing = None;
            shared
                .down_since
                .get_or_insert_with(tokio::time::Instant::now);
            for route in std::mem::take(&mut shared.routes).into_values() {
                drop(route.incoming.send(Incoming::Closed(None)));
            }
        }
        self.ups_and_downs.send_replace(());
    }

    fn announce(&self) {
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        let Some(outgoing) = shared.outgoing.clone() else {
            return;
        };
        for (session, hosting) in &mut shared.hosting {
            if !std::mem::replace(&mut hosting.announced, true) {
                drop(outgoing.control.send(text(
                    &json!({"type":"host","sessionId":session,"incarnationId":hosting.incarnation}),
                )));
                if let Some(status) = &hosting.status {
                    drop(outgoing.control.send(status_message(
                        *session,
                        hosting.incarnation,
                        Some(status),
                    )));
                }
            }
        }
    }

    fn frame(&self, frame: &[u8]) {
        let Some((id, payload)) = frame
            .split_at_checked(PIPE_ID)
            .and_then(|(id, payload)| Some((Uuid::from_slice(id).ok()?, payload)))
        else {
            return;
        };
        let Ok(mut shared) = self.shared.lock() else {
            return;
        };
        let Some(route) = shared.routes.get(&id) else {
            return;
        };
        if route.waiting.fetch_add(payload.len(), Ordering::AcqRel) + payload.len()
            > PIPE_WAITING_BYTES
            || route
                .incoming
                .send(Incoming::Data(payload.to_vec()))
                .is_err()
        {
            shared.routes.remove(&id);
            if let Some(outgoing) = &shared.outgoing {
                drop(
                    outgoing
                        .control
                        .send(text(&json!({"type":"close","pipe":id}))),
                );
            }
        }
    }

    fn message(self: &Arc<Self>, value: &Value) -> Result<Option<wire::Notice>> {
        let mut shared = self.shared.lock().map_err(|_| Error::Closed)?;
        let outgoing = shared.outgoing.clone().ok_or(Error::Closed)?;
        match wire::text(value, "type")? {
            "pong" => {}
            "changed" => return Ok(Some(wire::Notice::Changed(wire::Change::read(value)?))),
            "terminal" => {
                return Ok(Some(wire::Notice::Terminal(wire::TerminalNotice::read(
                    value,
                )?)));
            }
            "unhosted" => {
                if let Some(hosting) = shared.hosting.get_mut(&wire::id(value, "sessionId")?) {
                    hosting.announced = false;
                    drop(hosting.events.try_send(HostEvent::Refused(refusal(value))));
                }
            }
            "accessChanged" => {
                if let Some(hosting) = shared.hosting.get(&wire::id(value, "sessionId")?) {
                    drop(hosting.events.try_send(HostEvent::AccessChanged));
                }
            }
            "viewer" => {
                let (id, session) = (wire::id(value, "pipe")?, wire::id(value, "sessionId")?);
                let (user, device) = (
                    wire::text(value, "userId")?.to_owned(),
                    wire::text(value, "deviceId")?.to_owned(),
                );
                let event = HostEvent::Viewer {
                    pipe: self.route(&mut shared, id, &outgoing),
                    user,
                    device,
                };
                let refused = match shared.hosting.get(&session) {
                    Some(hosting) => hosting
                        .events
                        .try_send(event)
                        .err()
                        .map(mpsc::error::TrySendError::into_inner),
                    None => Some(event),
                };
                if refused.is_some() {
                    shared.routes.remove(&id);
                    drop(
                        outgoing
                            .control
                            .send(text(&json!({"type":"close","pipe":id}))),
                    );
                }
                drop(shared);
                drop(refused);
                return Ok(None);
            }
            "caller" => {
                let refused = self.caller(&mut shared, &outgoing, value)?;
                drop(shared);
                drop(refused);
                return Ok(None);
            }
            "hosts" => return Ok(Some(wire::Notice::Hosts(wire::hosts(value)?))),
            "presence" => {
                return Ok(Some(wire::Notice::Elsewhere(serde_json::from_value(
                    value.clone(),
                )?)));
            }
            "closed" => {
                if let Some(route) = shared.routes.remove(&wire::id(value, "pipe")?) {
                    let error =
                        (value["status"].as_u64().unwrap_or(0) != 0).then(|| refusal(value));
                    drop(route.incoming.send(Incoming::Closed(error)));
                }
            }
            _ => return Err(invalid("Unsupported device connection message.")),
        }
        Ok(None)
    }

    fn caller(
        self: &Arc<Self>,
        shared: &mut Shared,
        outgoing: &Outgoing,
        value: &Value,
    ) -> Result<Option<Pipe>> {
        let id = wire::id(value, "pipe")?;
        let (user, device) = (
            wire::text(value, "userId")?.to_owned(),
            wire::text(value, "deviceId")?.to_owned(),
        );
        let pipe = self.route(shared, id, outgoing);
        #[cfg(feature = "host")]
        let refused = match &shared.callers {
            Some(callers) => callers
                .try_send(Caller { pipe, user, device })
                .err()
                .map(|refused| refused.into_inner().pipe),
            None => Some(pipe),
        };
        #[cfg(not(feature = "host"))]
        let refused = {
            drop((user, device));
            Some(pipe)
        };
        if refused.is_some() {
            shared.routes.remove(&id);
            drop(
                outgoing
                    .control
                    .send(text(&json!({"type":"close","pipe":id}))),
            );
        }
        Ok(refused)
    }
}

fn refusal(value: &Value) -> Error {
    Error::Backend {
        status: value["status"]
            .as_u64()
            .and_then(|status| u16::try_from(status).ok())
            .unwrap_or(500),
        message: super::super::http::backend_text(&serde_json::json!({"error": value["message"]}))
            .unwrap_or_else(|| text!("The Kodosi server could not complete the request.")),
        limit: None,
    }
}

/// Tracks link liveness. Because sleep or the network can silently drop a connection,
/// triggers an immediate probe after wake or unanswered sends and enforces a short reply timeout.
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
    let socket = socket(network, credentials).await?;
    let (mut sink, mut stream) = socket.split();
    let (control, mut controls) = mpsc::unbounded_channel();
    let (frames, mut waiting) = mpsc::channel(WAITING_FRAMES);
    let link = Arc::clone(&network.inner.link);
    link.connected(Outgoing {
        control: control.clone(),
        frames,
    });
    let _disconnect = DropGuard::new(link.as_ref(), Link::disconnected);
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
        loop {
            tokio::select! {
                _ = heartbeat.tick() => drop(control.send(text(&json!({"type":"ping"})))),
                _ = presence.tick() => link.refresh_presence(),
                _ = check.tick() => {
                    let now = Moment::now();
                    if hearing.asks(now) {
                        drop(control.send(text(&json!({"type":"ping"}))));
                    }
                    if hearing.silent(now.monotonic) {
                        return Err(Error::Closed);
                    }
                }
                () = sent.notified() => hearing.sent(tokio::time::Instant::now()),
                () = link.probed.notified() => {
                    drop(control.send(text(&json!({"type":"ping"}))));
                    hearing.expect(tokio::time::Instant::now());
                }
                () = link.changed.notified() => link.announce(),
                () = network.inner.friends_changed.notified() => drop(notices.send(wire::Notice::Changed(wire::Change::of("friends")))),
                incoming = stream.next() => {
                    let message = incoming.ok_or(Error::Closed)?.map_err(|error| invalid(error.to_string()))?;
                    hearing.heard(tokio::time::Instant::now());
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
                }
            }
        }
    };
    tokio::select! {
        result = writer => result,
        result = reader => result,
    }
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    fn connect(link: &Arc<Link>) -> mpsc::UnboundedReceiver<Message> {
        let (control, controls) = mpsc::unbounded_channel();
        let (frames, _waiting) = mpsc::channel(1);
        link.connected(Outgoing { control, frames });
        controls
    }

    fn messages(controls: &mut mpsc::UnboundedReceiver<Message>) -> Vec<Value> {
        let mut messages = Vec::new();
        while let Ok(Message::Text(text)) = controls.try_recv() {
            messages.push(serde_json::from_str(&text).unwrap());
        }
        messages
    }

    #[test]
    fn each_new_device_connection_hears_the_terminal_and_then_its_status() {
        let link = Arc::new(Link::default());
        let hosted = link.host(Uuid::now_v7(), Uuid::now_v7());
        let status = TerminalStatus {
            program: Some("claude".to_owned()),
            account: Some(1),
            state: Some(crate::terminal::ProgramState::Working),
            ..TerminalStatus::default()
        };
        hosted.share(Some(status.clone()));
        let mut first = connect(&link);
        let sent = messages(&mut first);
        assert_eq!(sent[2]["status"]["account"], 1);
        assert_eq!(
            sent.iter()
                .map(|message| message["type"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["presence", "host", "status"]
        );
        assert_eq!(
            serde_json::from_value::<TerminalStatus>(sent[2]["status"].clone()).unwrap(),
            status
        );
        hosted.share(None);
        assert_eq!(messages(&mut first)[0]["status"], Value::Null);
        link.disconnected();
        let mut second = connect(&link);
        assert_eq!(messages(&mut second).len(), 2);
    }

    #[test]
    fn a_device_says_where_its_person_is_after_ready_on_each_change_and_again_while_present() {
        let link = Arc::new(Link::default());
        let states = |controls: &mut mpsc::UnboundedReceiver<Message>| {
            messages(controls)
                .into_iter()
                .map(|message| message["state"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        link.present(Presence::Kodosi);
        let mut controls = connect(&link);
        assert_eq!(states(&mut controls), ["kodosi"]);
        link.present(Presence::Kodosi);
        link.present(Presence::Here);
        assert_eq!(states(&mut controls), ["here"]);
        link.refresh_presence();
        assert_eq!(states(&mut controls), ["here"]);
        link.present(Presence::Idle);
        link.refresh_presence();
        link.present(Presence::Away);
        assert_eq!(states(&mut controls), ["away"]);
        link.disconnected();
        assert_eq!(states(&mut connect(&link)), ["away"]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_waits_for_the_device_link_to_come_back() {
        let link = Arc::new(Link::default());
        let opening = tokio::spawn({
            let link = Arc::clone(&link);
            async move {
                link.open(Uuid::now_v7(), Uuid::now_v7())
                    .await
                    .map(|pipe| pipe.id())
            }
        });
        tokio::time::sleep(Duration::from_secs(3)).await;
        let mut controls = connect(&link);
        let pipe = opening.await.unwrap().unwrap();
        let sent = messages(&mut controls);
        assert_eq!(sent[1]["type"], "open");
        assert_eq!(sent[1]["pipe"], pipe.to_string());
    }

    #[test]
    fn after_a_sleep_the_link_must_hear_from_the_server_soon() {
        let start = Moment::now();
        let mut hearing = Hearing::new(start);
        let awake = Moment {
            monotonic: start.monotonic + WAKE_CHECK,
            wall: start.wall + WAKE_CHECK,
        };
        assert!(!hearing.asks(awake));
        assert!(!hearing.silent(awake.monotonic + WAKE_ANSWER));
        let woken = Moment {
            monotonic: awake.monotonic + WAKE_CHECK,
            wall: awake.wall + Duration::from_mins(30),
        };
        assert!(hearing.asks(woken));
        assert!(!hearing.silent(woken.monotonic));
        assert!(hearing.silent(woken.monotonic + WAKE_ANSWER));
        hearing.heard(woken.monotonic + Duration::from_secs(1));
        assert!(!hearing.silent(woken.monotonic + WAKE_ANSWER));
        assert!(hearing.silent(woken.monotonic + SILENCE + Duration::from_secs(2)));
    }

    #[test]
    fn frames_that_the_server_leaves_unanswered_make_the_link_ask_it() {
        let start = Moment::now();
        let mut hearing = Hearing::new(start);
        let after = |seconds| Moment {
            monotonic: start.monotonic + Duration::from_secs(seconds),
            wall: start.wall + Duration::from_secs(seconds),
        };
        hearing.sent(after(0).monotonic);
        hearing.heard(after(1).monotonic);
        assert!(!hearing.asks(after(4)));
        hearing.sent(after(4).monotonic);
        hearing.sent(after(5).monotonic);
        assert!(!hearing.asks(after(5)));
        assert!(hearing.asks(after(6)));
        assert!(!hearing.asks(after(8)));
        assert!(!hearing.silent(after(10).monotonic));
        assert!(hearing.silent(after(11).monotonic));
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_ends_the_wait_of_the_device_link_to_connect_again() {
        let link = Arc::new(Link::default());
        let opening = tokio::spawn({
            let link = Arc::clone(&link);
            async move {
                link.open(Uuid::now_v7(), Uuid::now_v7())
                    .await
                    .map(|pipe| pipe.id())
            }
        });
        let started = tokio::time::Instant::now();
        assert_eq!(
            link.wait_to_reconnect(Duration::from_secs(15), true).await,
            Wait::Wanted
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        let _controls = connect(&link);
        opening.await.unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_wait_that_may_not_hurry_runs_in_full_although_a_terminal_wants_the_link() {
        let link = Link::default();
        link.wanted.notify_one();
        let started = tokio::time::Instant::now();
        assert_eq!(
            link.wait_to_reconnect(Duration::from_secs(15), false).await,
            Wait::Full
        );
        assert!(started.elapsed() >= Duration::from_secs(15));
        assert_eq!(
            link.wait_to_reconnect(Duration::from_secs(15), true).await,
            Wait::Wanted
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_fails_when_the_device_link_stays_away() {
        let link = Arc::new(Link::default());
        let started = tokio::time::Instant::now();
        let failure = link
            .open(Uuid::now_v7(), Uuid::now_v7())
            .await
            .err()
            .unwrap();
        assert!(started.elapsed() >= LINK_WAIT);
        assert_eq!(
            failure.to_string(),
            "Kodosi could not reach the connection service."
        );
    }

    #[tokio::test]
    async fn a_viewer_notice_without_its_person_opens_no_pipe_and_the_link_goes_on() {
        let link = Arc::new(Link::default());
        let session = Uuid::now_v7();
        let _controls = connect(&link);
        let notice = |user: Value| json!({"type":"viewer","pipe":Uuid::now_v7(),"sessionId":session,"userId":user,"deviceId":"phone"});
        let (read, refused) = std::sync::mpsc::channel();
        std::thread::spawn({
            let (link, notice) = (Arc::clone(&link), notice(json!(7)));
            move || read.send(link.message(&notice).is_err()).unwrap()
        });
        assert_eq!(refused.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert!(link.shared.lock().unwrap().routes.is_empty());
        let mut hosted = link.host(session, Uuid::now_v7());
        assert!(link.message(&notice(json!("friend"))).unwrap().is_none());
        assert!(matches!(
            hosted.events.try_recv(),
            Ok(HostEvent::Viewer { user, .. }) if user == "friend"
        ));
    }
}
