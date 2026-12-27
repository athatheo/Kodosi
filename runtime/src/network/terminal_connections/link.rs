//! The one connection of this device to the server, and the pipes to other devices that go over it.

use std::{
    collections::BTreeMap,
    sync::{Arc, MutexGuard, PoisonError},
    time::Duration,
};

use bytes::Bytes;
use serde_json::{Value, json};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc, watch},
};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use super::{
    channel::{self, Transport},
    route,
};
use crate::{
    network::{Error, Moment, Result, TerminalStatus, http, invalid, wire},
    protocol::Presence,
};

mod running;
pub(crate) use running::run;

const SEND: Duration = Duration::from_secs(10);
pub(super) const PIPE_ID: usize = 16;
const LINK_WAIT: Duration = Duration::from_secs(10);
const WAKE_CHECK: Duration = Duration::from_secs(2);

#[cfg_attr(
    feature = "phone",
    expect(
        dead_code,
        reason = "only a host registers sessions on the device link"
    )
)]
pub(crate) enum HostEvent {
    Refused(Error),
    Viewer(Visitor),
}

/// Another device that opened a pipe to this one, as the server names it.
#[cfg_attr(
    feature = "phone",
    expect(dead_code, reason = "only a computer lets another device in")
)]
pub(crate) struct Visitor {
    pub(super) pipe: Pipe,
    pub(super) user: String,
    pub(super) device: String,
}

#[derive(PartialEq, Eq)]
enum PipeKind {
    View,
    Call,
}

struct Route {
    kind: PipeKind,
    incoming: channel::Delivery,
}

#[cfg_attr(
    feature = "phone",
    expect(
        dead_code,
        reason = "only a host registers sessions on the device link"
    )
)]
struct Hosting {
    registration: Uuid,
    incarnation: Uuid,
    events: mpsc::Sender<HostEvent>,
    access_changed: Arc<Notify>,
    announced: bool,
    status: Option<TerminalStatus>,
}

#[derive(Clone)]
struct Outgoing {
    runtime: Handle,
    control: mpsc::UnboundedSender<Message>,
    frames: mpsc::Sender<Message>,
}

#[derive(Default)]
struct Shared {
    routes: BTreeMap<Uuid, Route>,
    hosting: BTreeMap<Uuid, Hosting>,
    presence: Presence,
    /// The server names a caller only to a computer that answers calls.
    callers: Option<mpsc::Sender<Visitor>>,
}

/// Whether the server hears this device.
#[derive(Default)]
pub(crate) struct Line {
    outgoing: Option<Outgoing>,
    connects: u64,
    wanted: usize,
    /// Since when somebody wants the connection and it is down.
    down_since: Option<tokio::time::Instant>,
}

/// Whoever holds it wants the connection.
pub(crate) struct Wanted<'a>(&'a Link);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    Full,
    /// Somebody waits for the connection.
    Needed,
    /// The app asked for it, or the computer slept.
    Anew,
}

/// The one connection of this device to the server. Whoever needs both locks takes `shared` first.
#[derive(Default)]
pub(crate) struct Link {
    shared: std::sync::Mutex<Shared>,
    line: watch::Sender<Line>,
    background: watch::Sender<bool>,
    needed: Notify,
    asked: Notify,
    probed: Notify,
}

#[cfg(feature = "host")]
pub(crate) struct Hosted {
    link: Arc<Link>,
    session: Uuid,
    registration: Uuid,
    pub(super) events: mpsc::Receiver<HostEvent>,
    /// Apart from the events, whose queue can be full.
    pub(super) access_changed: Arc<Notify>,
}

#[cfg(feature = "host")]
impl Hosted {
    pub(super) fn share(&self, status: Option<TerminalStatus>) {
        let mut shared = self.link.shared();
        let hosting = shared.hosting.get_mut(&self.session);
        let Some(hosting) = hosting.filter(|kept| kept.registration == self.registration) else {
            return;
        };
        if hosting.announced {
            let run = hosting.incarnation;
            self.link
                .tell(&status_message(self.session, run, status.as_ref()));
        }
        hosting.status = status;
    }
}

#[cfg(feature = "host")]
impl Drop for Hosted {
    fn drop(&mut self) {
        let mut shared = self.link.shared();
        let hosting = shared.hosting.get(&self.session);
        if hosting.is_some_and(|hosting| hosting.registration == self.registration) {
            shared.hosting.remove(&self.session);
            self.link
                .tell(&json!({"type":"unhost","sessionId":self.session}));
        }
    }
}

pub(crate) struct Pipe {
    id: Uuid,
    link: Arc<Link>,
    outgoing: Outgoing,
    incoming: channel::Inbox,
}

impl Pipe {
    pub(super) const fn id(&self) -> Uuid {
        self.id
    }
}

impl Transport for Pipe {
    fn send<'a>(
        &self,
        bytes: &'a mut Option<Vec<u8>>,
    ) -> impl Future<Output = Result<()>> + Send + use<'a> {
        let frames = self.outgoing.frames.clone();
        let id = self.id;
        async move {
            let permit = tokio::time::timeout(SEND, frames.reserve())
                .await
                .map_err(|_| Error::Closed)?
                .map_err(|_| Error::Closed)?;
            if let Some(payload) = bytes.take() {
                let mut frame = Vec::with_capacity(PIPE_ID + payload.len());
                frame.extend_from_slice(id.as_bytes());
                frame.extend_from_slice(&payload);
                permit.send(Message::binary(frame));
            }
            Ok(())
        }
    }

    async fn receive(&mut self) -> Result<Option<Bytes>> {
        self.incoming.receive().await
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let open = self.link.shared().routes.remove(&self.id);
        if open.is_some() {
            // Close follows this pipe’s final frames, even when a client thread drops it.
            let close = text(&json!({"type":"close","pipe":self.id}));
            if let Err(mpsc::error::TrySendError::Full(close)) =
                self.outgoing.frames.try_send(close)
            {
                let frames = self.outgoing.frames.clone();
                self.outgoing.runtime.spawn(async move {
                    let _sent = tokio::time::timeout(SEND, frames.send(close)).await;
                });
            }
        }
    }
}

fn text(value: &Value) -> Message {
    Message::text(value.to_string())
}

fn status_message(session: Uuid, run: Uuid, status: Option<&TerminalStatus>) -> Value {
    json!({"type":"status","sessionId":session,"incarnationId":run,"status":status})
}

fn presence_message(presence: Presence) -> Value {
    json!({"type":"presence","state":presence})
}

impl Drop for Wanted<'_> {
    fn drop(&mut self) {
        self.0.line.send_modify(|line| {
            line.wanted -= 1;
            line.down_since.take_if(|_| line.wanted == 0);
        });
    }
}

impl Link {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(feature = "host")]
    pub(crate) fn host(self: &Arc<Self>, session: Uuid, incarnation: Uuid) -> Hosted {
        let (events, received) = mpsc::channel(128);
        let registration = Uuid::now_v7();
        let access_changed = Arc::<Notify>::default();
        let hosting = Hosting {
            registration,
            incarnation,
            events,
            access_changed: Arc::clone(&access_changed),
            announced: false,
            status: None,
        };
        self.shared().hosting.insert(session, hosting);
        self.announce();
        Hosted {
            link: Arc::clone(self),
            session,
            registration,
            events: received,
            access_changed,
        }
    }

    pub(crate) async fn open(self: &Arc<Self>, session: Uuid, incarnation: Uuid) -> Result<Pipe> {
        self.until_connected().await;
        self.request(
            PipeKind::View,
            |id| json!({"type":"open","pipe":id,"sessionId":session,"incarnationId":incarnation}),
        )
    }

    fn outgoing(&self) -> Option<Outgoing> {
        self.line.borrow().outgoing.clone()
    }

    /// Tells the server, if it hears this device.
    fn tell(&self, message: &Value) {
        if let Some(outgoing) = &self.line.borrow().outgoing {
            drop(outgoing.control.send(text(message)));
        }
    }

    pub(super) fn relay(&self, pipe: Uuid) {
        self.tell(&json!({"type":"relay","pipe":pipe}));
    }

    pub(crate) async fn call(self: &Arc<Self>, device: &str) -> Result<Pipe> {
        self.until_connected().await;
        self.request(
            PipeKind::Call,
            |id| json!({"type":"call","pipe":id,"deviceId":device}),
        )
    }

    async fn until_connected(&self) {
        let mut line = self.line.subscribe();
        if line.borrow().outgoing.is_none() {
            self.needed.notify_one();
            let connected = line.wait_for(|line| line.outgoing.is_some());
            drop(tokio::time::timeout(LINK_WAIT, connected).await);
        }
    }

    pub(crate) async fn wait_to_reconnect(&self, delay: Duration, hurry: bool) -> Wait {
        let started = Moment::now();
        let mut check = tokio::time::interval(WAKE_CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let full = tokio::time::sleep(delay);
        tokio::pin!(full);
        loop {
            tokio::select! {
                () = &mut full => return Wait::Full,
                () = self.asked.notified() => return Wait::Anew,
                () = self.needed.notified(), if hurry => return Wait::Needed,
                _ = check.tick() => {
                    if started.slept_until(Moment::now()) {
                        return Wait::Anew;
                    }
                }
            }
        }
    }

    pub(super) fn asked_anew(&self) -> impl Future<Output = ()> {
        self.asked.notified()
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
        let mut line = self.line.subscribe();
        drop(line.wait_for(|line| line.outgoing.is_none()).await);
    }

    pub(crate) fn present(&self, presence: Presence) {
        let presence = match presence {
            Presence::Idle => Presence::Away,
            presence => presence,
        };
        let mut shared = self.shared();
        if std::mem::replace(&mut shared.presence, presence) != presence {
            self.tell(&presence_message(presence));
        }
    }

    fn refresh_presence(&self) {
        let shared = self.shared();
        if shared.presence != Presence::Away {
            self.tell(&presence_message(shared.presence));
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn take_calls(&self, callers: mpsc::Sender<Visitor>) {
        self.shared().callers = Some(callers);
    }

    fn request(
        self: &Arc<Self>,
        kind: PipeKind,
        message: impl FnOnce(Uuid) -> Value,
    ) -> Result<Pipe> {
        let id = Uuid::now_v7();
        let mut shared = self.shared();
        let outgoing = self
            .outgoing()
            .ok_or_else(|| Error::Text(text!("Kodosi could not reach the connection service.")))?;
        let pipe = self.route(&mut shared, id, &outgoing, kind);
        drop(shared);
        outgoing
            .control
            .send(text(&message(id)))
            .map_err(|_| Error::Closed)?;
        Ok(pipe)
    }

    fn route(
        self: &Arc<Self>,
        shared: &mut Shared,
        id: Uuid,
        outgoing: &Outgoing,
        kind: PipeKind,
    ) -> Pipe {
        let (incoming, received) = channel::inbox();
        shared.routes.insert(id, Route { kind, incoming });
        Pipe {
            id,
            link: Arc::clone(self),
            outgoing: outgoing.clone(),
            incoming: received,
        }
    }

    /// The number of this connection.
    fn connected(&self, outgoing: Outgoing) -> u64 {
        let mut shared = self.shared();
        shared.routes.clear();
        for hosting in shared.hosting.values_mut() {
            hosting.announced = false;
        }
        self.line.send_modify(|line| {
            line.outgoing = Some(outgoing);
            line.connects += 1;
            line.down_since = None;
        });
        self.tell(&presence_message(shared.presence));
        drop(shared);
        self.announce();
        self.connects()
    }

    /// Another connection can have taken the place of this one.
    fn disconnected(&self, connection: u64) {
        let mut shared = self.shared();
        if self.connects() == connection {
            shared.routes.clear();
            self.line.send_modify(|line| {
                line.outgoing = None;
                line.down_since = (line.wanted > 0).then(tokio::time::Instant::now);
            });
        }
    }

    /// How often this device connected.
    pub(crate) fn connects(&self) -> u64 {
        self.line.borrow().connects
    }

    /// The connection that this device has now.
    pub(crate) fn connection(&self) -> Option<u64> {
        let line = self.line.borrow();
        line.outgoing.is_some().then_some(line.connects)
    }

    pub(crate) fn ups_and_downs(&self) -> watch::Receiver<Line> {
        self.line.subscribe()
    }

    pub(crate) fn down_since(&self) -> Option<tokio::time::Instant> {
        self.line.borrow().down_since
    }

    pub(crate) fn want(&self) -> Wanted<'_> {
        self.line.send_modify(|line| {
            line.wanted += 1;
            if line.outgoing.is_none() {
                line.down_since
                    .get_or_insert_with(tokio::time::Instant::now);
            }
        });
        Wanted(self)
    }

    fn announce(&self) {
        let mut shared = self.shared();
        if self.line.borrow().outgoing.is_none() {
            return;
        }
        for (session, hosting) in &mut shared.hosting {
            if !std::mem::replace(&mut hosting.announced, true) {
                let run = hosting.incarnation;
                self.tell(&json!({"type":"host","sessionId":session,"incarnationId":run}));
                if let Some(status) = &hosting.status {
                    self.tell(&status_message(*session, run, Some(status)));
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
        let mut shared = self.shared();
        let Some(route) = shared.routes.get_mut(&id) else {
            return;
        };
        let optional = route.kind == PipeKind::View && route::optional(payload);
        if route
            .incoming
            .push(Bytes::copy_from_slice(payload), optional)
            .is_err()
        {
            shared.routes.remove(&id);
            self.tell(&json!({"type":"close","pipe":id}));
        }
    }

    fn message(self: &Arc<Self>, value: &Value) -> Result<Option<wire::Notice>> {
        let mut shared = self.shared();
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
                    hosting.access_changed.notify_one();
                }
            }
            "viewer" => {
                let hosting = shared.hosting.get(&wire::id(value, "sessionId")?);
                let events = hosting.map(|hosting| hosting.events.clone());
                self.hand_on(
                    &mut shared,
                    PipeKind::View,
                    value,
                    events,
                    HostEvent::Viewer,
                )?;
            }
            "caller" => {
                let callers = shared.callers.clone();
                self.hand_on(&mut shared, PipeKind::Call, value, callers, |caller| caller)?;
            }
            "hosts" => return Ok(Some(wire::Notice::Hosts(wire::hosts(value)?))),
            "presence" => {
                return Ok(Some(wire::Notice::Elsewhere(serde_json::from_value(
                    value.clone(),
                )?)));
            }
            "closed" => {
                if let Some(route) = shared.routes.remove(&wire::id(value, "pipe")?)
                    && value["status"].as_u64().unwrap_or(0) != 0
                {
                    route.incoming.fail(refusal(value));
                }
            }
            _ => return Err(invalid("Unsupported device connection message.")),
        }
        Ok(None)
    }

    /// Gives a visitor to whoever it asks for, or closes its pipe.
    fn hand_on<T>(
        self: &Arc<Self>,
        shared: &mut Shared,
        kind: PipeKind,
        value: &Value,
        to: Option<mpsc::Sender<T>>,
        event: impl FnOnce(Visitor) -> T,
    ) -> Result<()> {
        let id = wire::id(value, "pipe")?;
        let (user, device) = (
            wire::text(value, "userId")?.to_owned(),
            wire::text(value, "deviceId")?.to_owned(),
        );
        let outgoing = self.outgoing().ok_or(Error::Closed)?;
        match to.and_then(|to| to.try_reserve_owned().ok()) {
            Some(place) => {
                let pipe = self.route(shared, id, &outgoing, kind);
                place.send(event(Visitor { pipe, user, device }));
            }
            None => self.tell(&json!({"type":"close","pipe":id})),
        }
        Ok(())
    }
}

fn refusal(value: &Value) -> Error {
    let status = value["status"].as_u64();
    let status = status.and_then(|status| u16::try_from(status).ok());
    let status = status.unwrap_or(500);
    Error::Backend {
        status,
        message: http::message(status, &json!({"error": value["message"]})),
        limit: None,
    }
}

#[cfg(all(test, feature = "host"))]
mod tests;
