use std::{collections::VecDeque, net::SocketAddr};

use bytes::Buf as _;
use futures_util::future::OptionFuture;
use tokio::{sync::watch, time::Instant};

use super::{
    channel::Transport,
    peers::{Lane, LaneEvent, Media},
    wire::Frame,
    *,
};

#[cfg(test)]
pub(super) mod tests;

const DATA: u8 = 0;
pub(super) const DATA_HEADER: usize = 1 + 2 * size_of::<u64>();
const ACK: u8 = 1;
const RESUME: u8 = 2;
const TRIAL: u8 = 3;
const RECEIPT: u8 = 4;
const SENDING: usize = 64;
const UNACKNOWLEDGED_BYTES: usize = 24 * 1024 * 1024;
const ACK_AFTER: Duration = Duration::from_millis(200);
const ACK_COUNT: u64 = 32;
const RACE_AFTER: Duration = ACK_AFTER.saturating_mul(2);
const STALL: Duration = Duration::from_secs(3);
const LATE: Duration = Duration::from_secs(1);
const RESUME_WAIT: Duration = Duration::from_secs(10);
const ANSWER_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Path {
    Relay,
    Direct,
    Forwarded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Viewer,
    #[cfg_attr(
        not(any(feature = "host", test)),
        expect(dead_code, reason = "only a host answers")
    )]
    Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Carrier {
    Relay,
    Lane,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Relay,
    Offering(Instant),
    Lane,
    Returning(Instant),
}

struct Trial {
    sequence: u64,
    pending: Option<Vec<u8>>,
}

struct Receipt {
    until: Instant,
    pending: Option<Vec<u8>>,
}

#[derive(Default)]
struct RelayQueue {
    required: Option<Vec<u8>>,
    receipt: Option<Receipt>,
    trial: Option<Trial>,
}

impl RelayQueue {
    fn next(&mut self) -> Option<&mut Option<Vec<u8>>> {
        if self.required.is_some() {
            return Some(&mut self.required);
        }
        if let Some(receipt) = &mut self.receipt
            && receipt.pending.is_some()
        {
            return Some(&mut receipt.pending);
        }
        let trial = self.trial.as_mut()?;
        trial.pending.is_some().then_some(&mut trial.pending)
    }
}

#[derive(Clone, Copy)]
enum Alarm {
    Close,
    LoseLane,
    Race,
    DropReceipt,
    Ack,
    Late,
}

pub(super) fn optional(message: &[u8]) -> bool {
    matches!(message.first(), Some(&TRIAL | &RECEIPT))
}

pub(super) struct Route {
    outgoing: mpsc::Sender<Vec<u8>>,
    incoming: channel::Inbox,
}

#[derive(Clone)]
pub(super) struct Paths {
    lanes: mpsc::Sender<Lane>,
    path: watch::Receiver<Path>,
    link: watch::Receiver<Option<Media>>,
    late: watch::Receiver<bool>,
}

impl Route {
    pub(super) fn new<R: Transport + 'static>(relay: R, role: Role) -> (Self, Paths) {
        let (outgoing, sent) = mpsc::channel(SENDING);
        let (delivered, incoming) = channel::inbox();
        let (lanes, attached) = mpsc::channel(1);
        let (moved, path) = watch::channel(Path::Relay);
        let (linked, link) = watch::channel(None);
        let (lateness, late) = watch::channel(false);
        tokio::spawn(
            Actor {
                relay,
                queue: RelayQueue::default(),
                lane: None,
                attached,
                role,
                phase: Phase::Relay,
                closing: None,
                next: 1,
                unacknowledged: VecDeque::new(),
                unacknowledged_bytes: 0,
                replay: 0,
                progress: Instant::now(),
                delivered: 0,
                told: 0,
                pending_ack: None,
                outgoing: sent,
                incoming: delivered,
                path: moved,
                link: linked,
                late: lateness,
            }
            .run(),
        );
        (
            Self { outgoing, incoming },
            Paths {
                lanes,
                path,
                link,
                late,
            },
        )
    }
}

impl Transport for Route {
    fn send<'a>(
        &self,
        bytes: &'a mut Option<Vec<u8>>,
    ) -> impl Future<Output = Result<()>> + Send + use<'a> {
        let outgoing = self.outgoing.clone();

        async move {
            let permit = outgoing.reserve().await.map_err(|_| Error::Closed)?;
            if let Some(payload) = bytes.take() {
                permit.send(payload);
            }
            Ok(())
        }
    }

    async fn receive(&mut self) -> Result<Option<Bytes>> {
        self.incoming.receive().await
    }
}

impl Paths {
    pub(super) fn attach(&self, lane: Lane) -> bool {
        self.lanes.try_send(lane).is_ok()
    }

    pub(super) fn late(&self) -> watch::Receiver<bool> {
        self.late.clone()
    }

    pub(super) fn path(&self) -> watch::Receiver<Path> {
        self.path.clone()
    }

    pub(super) fn link(&self) -> watch::Receiver<Option<Media>> {
        self.link.clone()
    }

    async fn went_direct(&mut self) -> bool {
        tokio::time::timeout(STALL * 2, self.path.wait_for(|path| *path != Path::Relay))
            .await
            .is_ok_and(|seen| seen.is_ok())
    }

    async fn back_on_relay(&mut self) -> bool {
        self.path
            .wait_for(|path| *path == Path::Relay)
            .await
            .is_ok()
    }
}

struct Actor<R> {
    relay: R,
    queue: RelayQueue,
    lane: Option<Lane>,
    attached: mpsc::Receiver<Lane>,
    role: Role,
    phase: Phase,
    closing: Option<Instant>,
    next: u64,
    unacknowledged: VecDeque<(u64, Bytes)>,
    unacknowledged_bytes: usize,
    replay: usize,
    progress: Instant,
    delivered: u64,
    told: u64,
    pending_ack: Option<(u64, Instant)>,
    outgoing: mpsc::Receiver<Vec<u8>>,
    incoming: channel::Delivery,
    path: watch::Sender<Path>,
    link: watch::Sender<Option<Media>>,
    late: watch::Sender<bool>,
}

impl<R: Transport> Actor<R> {
    async fn run(mut self) {
        if let Err(error) = self.serve().await {
            self.incoming.fail(error);
        }
    }

    async fn serve(&mut self) -> Result<()> {
        let timer = tokio::time::sleep_until(Instant::now());
        tokio::pin!(timer);
        loop {
            let idle = self.queue.required.is_none() && self.writing_since().is_none();
            let ready = idle && !matches!(self.phase, Phase::Returning(_));
            if self.closing.is_some()
                && idle
                && (self.unacknowledged.is_empty()
                    || (self.phase == Phase::Relay && self.replay == 0))
            {
                return Ok(());
            }
            let alarm = self.alarm(ready);
            if let Some((at, _)) = alarm
                && timer.deadline() != at
            {
                timer.as_mut().reset(at);
            }
            // Transport::send takes the frame only once it has a permit. A
            // blocked trial or reply never stops the active lane.
            let sending = self.queue.next().map(|frame| self.relay.send(frame));
            tokio::select! {
                biased;
                Some(lane) = self.attached.recv() => self.attach(lane)?,
                message = self.relay.receive() => match message? {
                    Some(message) => self.accept(Carrier::Relay, message)?,
                    None => return Ok(()),
                },
                () = &mut timer, if alarm.is_some() => {
                    if let Some((_, action)) = alarm {
                        self.on_alarm(action)?;
                    }
                }
                Some(result) = OptionFuture::from(sending) => result?,
                message = next_on(&mut self.lane) => match message {
                    LaneEvent::Received(message) => self.accept(Carrier::Lane, message.into())?,
                    LaneEvent::Sent => {}
                    LaneEvent::Lost => self.lost()?,
                },
                () = std::future::ready(()), if ready && self.replay > 0 => {
                    let index = self.unacknowledged.len() - self.replay;
                    self.replay -= 1;
                    self.send_record(index)?;
                }
                payload = self.outgoing.recv(), if ready && self.replay == 0 && self.closing.is_none() => match payload {
                    Some(payload) => self.send(payload)?,
                    None => {
                        self.closing = Some(Instant::now());
                        self.ack()?;
                    }
                },
            }
            self.tell_late();
        }
    }

    fn attach(&mut self, lane: Lane) -> Result<()> {
        if self.phase != Phase::Relay || self.closing.is_some() {
            return Ok(());
        }
        self.lane = Some(lane);
        if self.role == Role::Viewer {
            self.phase = Phase::Offering(Instant::now());
            self.send_number(Carrier::Lane, RESUME)?;
        }
        Ok(())
    }

    fn accept(&mut self, from: Carrier, mut message: Bytes) -> Result<()> {
        if from == Carrier::Lane && optional(&message) {
            return Err(broken());
        }
        match message.try_get_u8().map_err(|_| broken())? {
            kind @ (DATA | TRIAL) => {
                let sequence = message.try_get_u64().map_err(|_| broken())?;
                if kind == DATA {
                    self.acknowledge(message.try_get_u64().map_err(|_| broken())?);
                } else if !matches!(self.phase, Phase::Lane | Phase::Offering(_)) {
                    return Ok(());
                }
                if sequence == 0 || message.is_empty() {
                    return Err(broken());
                }
                if sequence == self.delivered + 1 {
                    if self.closing.is_none() && !self.incoming.push(message, kind == TRIAL)? {
                        return Ok(());
                    }
                    self.delivered = sequence;
                } else if sequence > self.delivered + 1 {
                    return Err(broken());
                }
                if kind == TRIAL {
                    // An echo on the working half of a broken lane is not
                    // proof the original key made it through that lane.
                    self.queue.receipt = Some(Receipt {
                        until: Instant::now() + STALL,
                        pending: Some(numbered(RECEIPT, sequence)),
                    });
                } else if sequence >= self.told {
                    // A replay can cross a switch that canceled the old ACK.
                    let (upto, at) = self
                        .pending_ack
                        .get_or_insert_with(|| (sequence, Instant::now() + ACK_AFTER));
                    *upto = (*upto).max(sequence);
                    if *upto - self.told >= ACK_COUNT {
                        *at = Instant::now();
                    }
                }
            }
            ACK => self.acknowledge(number(&message)?),
            RECEIPT => {
                let received = number(&message)?;
                if let Some(trial) = &self.queue.trial
                    && trial.pending.is_none()
                    && trial.sequence == received
                {
                    self.acknowledge(received);
                    self.lost()?;
                }
            }
            RESUME => self.resumed(from, number(&message)?)?,
            _ => return Err(broken()),
        }
        Ok(())
    }

    fn resumed(&mut self, from: Carrier, received: u64) -> Result<()> {
        let answer = match from {
            Carrier::Relay => {
                self.abandon_lane();
                !matches!(self.phase, Phase::Returning(_)) || self.queue.required.is_some()
            }
            Carrier::Lane => match self.phase {
                Phase::Offering(_) => false,
                Phase::Relay => true,
                Phase::Lane | Phase::Returning(_) => return Err(broken()),
            },
        };
        self.acknowledge(received);
        self.queue.required = None;
        if from == Carrier::Relay {
            self.queue.trial = None;
            self.queue.receipt = None;
        }
        if answer {
            self.send_number(from, RESUME)?;
        }
        self.replay = self.unacknowledged.len();
        self.phase = match from {
            Carrier::Relay => Phase::Relay,
            Carrier::Lane => Phase::Lane,
        };
        self.progress = Instant::now();
        self.publish();
        Ok(())
    }

    fn lost(&mut self) -> Result<()> {
        self.abandon_lane();
        if matches!(self.phase, Phase::Lane | Phase::Offering(_)) {
            self.queue = RelayQueue::default();
            if self.unacknowledged.is_empty()
                && self.outgoing.is_closed()
                && self.outgoing.is_empty()
            {
                self.phase = Phase::Relay;
            } else {
                self.phase = Phase::Returning(Instant::now());
                self.send_number(Carrier::Relay, RESUME)?;
            }
        }
        self.publish();
        Ok(())
    }

    fn send(&mut self, payload: Vec<u8>) -> Result<()> {
        let sequence = self.next;
        self.next += 1;
        if self.unacknowledged.is_empty() {
            self.progress = Instant::now();
        }
        self.unacknowledged_bytes += payload.len();
        if self.unacknowledged_bytes > UNACKNOWLEDGED_BYTES {
            return Err(Error::Closed);
        }
        let index = self.unacknowledged.len();
        self.unacknowledged.push_back((sequence, payload.into()));
        self.send_record(index)
    }

    fn send_record(&mut self, index: usize) -> Result<()> {
        self.take_ack();
        let (sequence, payload) = &self.unacknowledged[index];
        if self.phase == Phase::Lane {
            self.lane
                .as_mut()
                .ok_or(Error::Closed)?
                .queue(&data_header(*sequence, self.told), payload.clone())
        } else {
            self.queue.required = Some(data(*sequence, self.told, payload));
            Ok(())
        }
    }

    fn writing_since(&self) -> Option<Instant> {
        self.lane.as_ref().and_then(Lane::writing_since)
    }

    fn send_number(&mut self, to: Carrier, kind: u8) -> Result<()> {
        if kind == RESUME {
            self.pending_ack = None;
            self.told = self.delivered;
        }
        let message = numbered(kind, self.told);
        match to {
            Carrier::Relay => self.queue.required = Some(message),
            Carrier::Lane => self
                .lane
                .as_mut()
                .ok_or(Error::Closed)?
                .queue(&[], message.into())?,
        }
        Ok(())
    }

    fn abandon_lane(&mut self) {
        if let Some(lane) = self.lane.take() {
            lane.abandon();
        }
    }

    fn acknowledge(&mut self, upto: u64) {
        let mut advanced = false;
        while let Some((_, payload)) = self
            .unacknowledged
            .pop_front_if(|(sequence, _)| *sequence <= upto)
        {
            self.unacknowledged_bytes -= payload.len();
            advanced = true;
        }
        if advanced {
            self.replay = self.replay.min(self.unacknowledged.len());
            self.progress = Instant::now();
            self.queue.trial = None;
        }
    }

    fn take_ack(&mut self) -> bool {
        if let Some((sequence, _)) = self.pending_ack.take() {
            self.told = sequence;
            return true;
        }
        false
    }

    fn ack(&mut self) -> Result<()> {
        if !self.take_ack() {
            return Ok(());
        }
        let to = if self.phase == Phase::Lane {
            Carrier::Lane
        } else {
            Carrier::Relay
        };
        self.send_number(to, ACK)
    }

    fn alarm(&self, ready: bool) -> Option<(Instant, Alarm)> {
        let waiting = !self.unacknowledged.is_empty();
        let path = match self.phase {
            Phase::Offering(since) => Some((since + STALL, Alarm::LoseLane)),
            Phase::Returning(since) => Some((since + RESUME_WAIT, Alarm::Close)),
            Phase::Lane if waiting && self.queue.trial.is_none() => {
                Some((self.progress + RACE_AFTER, Alarm::Race))
            }
            Phase::Lane if waiting => Some((self.progress + STALL, Alarm::LoseLane)),
            _ => None,
        };
        [
            self.closing
                .map(|since| (since + RESUME_WAIT, Alarm::Close)),
            path,
            self.writing_since()
                .map(|since| (since + STALL, Alarm::LoseLane)),
            self.queue
                .receipt
                .as_ref()
                .filter(|r| r.pending.is_some())
                .map(|r| (r.until, Alarm::DropReceipt)),
            self.pending_ack
                .filter(|_| ready)
                .map(|(_, at)| (at, Alarm::Ack)),
            (waiting && !*self.late.borrow()).then(|| (self.progress + LATE, Alarm::Late)),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|(at, _)| *at)
    }

    fn on_alarm(&mut self, alarm: Alarm) -> Result<()> {
        match alarm {
            Alarm::Close => return Err(Error::Closed),
            Alarm::LoseLane => self.lost()?,
            Alarm::Race => {
                if let Some((sequence, payload)) = self.unacknowledged.front() {
                    let mut copy = numbered(TRIAL, *sequence);
                    copy.extend_from_slice(payload);
                    self.queue.trial = Some(Trial {
                        sequence: *sequence,
                        pending: Some(copy),
                    });
                }
            }
            Alarm::DropReceipt => self.queue.receipt = None,
            Alarm::Ack => self.ack()?,
            Alarm::Late => {}
        }
        Ok(())
    }

    fn tell_late(&self) {
        let late = !self.unacknowledged.is_empty() && self.progress.elapsed() >= LATE;
        self.late
            .send_if_modified(|current| std::mem::replace(current, late) != late);
    }

    fn publish(&self) {
        let lane = self.lane.as_ref().filter(|_| self.phase == Phase::Lane);
        let path = match lane {
            Some(lane) if lane.forwarded() => Path::Forwarded,
            Some(_) => Path::Direct,
            None => Path::Relay,
        };
        self.path.send_if_modified(|current| {
            let changed = *current != path;
            *current = path;
            changed
        });
        let media = lane.and_then(Lane::media);
        self.link.send_if_modified(|current| {
            let changed = match (current.as_ref(), media.as_ref()) {
                (Some(current), Some(media)) => !current.same(media),
                (None, None) => false,
                _ => true,
            };
            if changed {
                current.clone_from(&media);
            }
            changed
        });
    }
}

async fn next_on(lane: &mut Option<Lane>) -> LaneEvent {
    match lane {
        Some(lane) => lane.next().await,
        None => std::future::pending().await,
    }
}

fn broken() -> Error {
    invalid("The route of the terminal channel is broken.")
}

fn data_header(sequence: u64, acknowledged: u64) -> [u8; DATA_HEADER] {
    let mut header = [DATA; DATA_HEADER];
    header[1..9].copy_from_slice(&sequence.to_be_bytes());
    header[9..].copy_from_slice(&acknowledged.to_be_bytes());
    header
}

fn data(sequence: u64, acknowledged: u64, payload: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(DATA_HEADER + payload.len());
    message.extend_from_slice(&data_header(sequence, acknowledged));
    message.extend_from_slice(payload);
    message
}

fn numbered(kind: u8, number: u64) -> Vec<u8> {
    let mut message = Vec::with_capacity(9);
    message.push(kind);
    message.extend_from_slice(&number.to_be_bytes());
    message
}

fn number(rest: &[u8]) -> Result<u64> {
    <[u8; 8]>::try_from(rest)
        .map(u64::from_be_bytes)
        .map_err(|_| broken())
}

pub(super) struct Finder {
    frames: mpsc::Receiver<Frame>,
    side: Side,
    relayed: Option<(Arc<Peers>, Uuid)>,
    stop: CancellationToken,
}

enum Side {
    Viewer {
        answers: watch::Sender<Vec<SocketAddr>>,
    },
    #[cfg(feature = "host")]
    Host {
        peers: Arc<Peers>,
        paths: Paths,
        key: Vec<u8>,
        pipe: Uuid,
        own: bool,
        frames: mpsc::Sender<Frame>,
        answering: Option<tokio::task::AbortHandle>,
    },
    Relay {
        #[cfg_attr(
            not(feature = "host"),
            expect(dead_code, reason = "only a host answers")
        )]
        frames: mpsc::Sender<Frame>,
    },
}

impl Finder {
    pub(super) fn viewer(
        peers: Option<Arc<Peers>>,
        paths: Paths,
        (host_key, pipe, own): (Vec<u8>, Uuid, bool),
        link: Arc<Link>,
    ) -> Self {
        let Some(peers) = peers else {
            return Self::relay();
        };
        let (frames, outgoing) = mpsc::channel(4);
        let stop = CancellationToken::new();
        let (answers, answered) = watch::channel(Vec::new());
        peers.wanted(pipe);
        let relayed = Some((Arc::clone(&peers), pipe));
        tokio::spawn(stop.clone().run_until_cancelled_owned(look(
            peers,
            paths,
            (host_key, pipe, own, link),
            frames,
            answered,
        )));
        Self {
            frames: outgoing,
            side: Side::Viewer { answers },
            relayed,
            stop,
        }
    }

    pub(super) fn relay() -> Self {
        let (frames, outgoing) = mpsc::channel(4);
        Self {
            frames: outgoing,
            side: Side::Relay { frames },
            relayed: None,
            stop: CancellationToken::new(),
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn host(
        peers: Option<Arc<Peers>>,
        paths: Paths,
        (viewer_key, pipe, own): (Vec<u8>, Uuid, bool),
    ) -> Self {
        let Some(peers) = peers else {
            return Self::relay();
        };
        let (frames, outgoing) = mpsc::channel(4);
        peers.wanted(pipe);
        Self {
            frames: outgoing,
            relayed: Some((Arc::clone(&peers), pipe)),
            side: Side::Host {
                peers,
                paths,
                key: viewer_key,
                pipe,
                own,
                frames,
                answering: None,
            },
            stop: CancellationToken::new(),
        }
    }

    pub(super) async fn next(&mut self) -> Option<Frame> {
        self.frames.recv().await
    }

    pub(super) fn heard(&mut self, frame: Frame) {
        match (&mut self.side, frame) {
            (Side::Viewer { answers }, Frame::PathAnswer { addresses }) => {
                drop(answers.send(addresses));
            }
            #[cfg(feature = "host")]
            (
                Side::Host {
                    peers,
                    paths,
                    key,
                    pipe,
                    own,
                    frames,
                    answering,
                },
                Frame::PathOffer { addresses },
            ) => {
                if let Some(earlier) = answering.take() {
                    earlier.abort();
                }
                *answering = Some(
                    tokio::spawn(self.stop.clone().run_until_cancelled_owned(answer(
                        Arc::clone(peers),
                        paths.clone(),
                        (key.clone(), *pipe, *own),
                        addresses,
                        frames.clone(),
                    )))
                    .abort_handle(),
                );
            }
            #[cfg(feature = "host")]
            (Side::Relay { frames }, Frame::PathOffer { .. }) => {
                drop(frames.try_send(Frame::PathAnswer {
                    addresses: Vec::new(),
                }));
            }
            _ => {}
        }
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some((peers, pipe)) = self.relayed.take() {
            peers.forget_relayed(pipe);
        }
        #[cfg(feature = "host")]
        if let Side::Host {
            answering: Some(answering),
            ..
        } = &self.side
        {
            answering.abort();
        }
    }
}

async fn look(
    peers: Arc<Peers>,
    mut paths: Paths,
    (host_key, pipe, own, link): (Vec<u8>, Uuid, bool, Arc<Link>),
    frames: mpsc::Sender<Frame>,
    mut answers: watch::Receiver<Vec<SocketAddr>>,
) {
    let mut failures = 0_u32;
    let mut changes = peers.changes();
    loop {
        let relays = peers.relays();
        if !own && !relays {
            return;
        }
        let find = async {
            let addresses = if own {
                peers.addresses().await
            } else {
                Vec::new()
            };
            answers.mark_unchanged();
            if addresses.is_empty() && !relays {
                return std::future::pending().await;
            }
            if relays {
                link.relay(pipe);
            }
            frames
                .send(Frame::PathOffer { addresses })
                .await
                .map_err(|_| Error::Closed)?;
            let theirs = match tokio::time::timeout(ANSWER_WAIT, answers.changed()).await {
                Ok(Err(_)) => return Err(Error::Closed),
                Ok(Ok(())) if own => answers.borrow_and_update().clone(),
                // Another person's host does not learn this device's address, whatever it answers.
                Ok(Ok(())) | Err(_) => Vec::new(),
            };
            if theirs.is_empty() && !relays {
                return Ok(None);
            }
            Ok(peers.reach(&host_key, &theirs, pipe).await)
        };
        let reached = tokio::select! {
            biased;
            change = changes.changed() => {
                if change.is_err() { return; }
                failures = 0;
                continue;
            }
            result = find => match result {
                Ok(Some(lane)) => paths.attach(lane) && paths.went_direct().await,
                Ok(None) => false,
                Err(_) => return,
            }
        };
        if reached {
            tracing::info!("a terminal connection went straight to its computer");
            let straight = tokio::time::Instant::now();
            if !paths.back_on_relay().await {
                return;
            }
            tracing::info!("a terminal connection went back to the relay");
            failures = if straight.elapsed() >= STABLE_CONNECTION {
                0
            } else {
                failures.saturating_add(1)
            };
        } else {
            failures = failures.saturating_add(1);
        }
        let pause = match failures {
            0 => Duration::from_secs(5),
            1 => Duration::from_secs(30),
            2 => Duration::from_mins(2),
            _ => Duration::from_mins(10),
        };
        tokio::select! {
            () = tokio::time::sleep(pause) => {}
            Ok(()) = changes.changed() => failures = 0,
            Ok(()) = answers.changed(), if own && !reached && failures == 1 => {}
        }
    }
}

#[cfg(feature = "host")]
async fn answer(
    peers: Arc<Peers>,
    paths: Paths,
    (viewer_key, pipe, own): (Vec<u8>, Uuid, bool),
    theirs: Vec<SocketAddr>,
    frames: mpsc::Sender<Frame>,
) {
    let (ours, theirs) = if own {
        (peers.addresses().await, theirs)
    } else {
        (Vec::new(), Vec::new())
    };
    let expected = peers.expect(&viewer_key, pipe);
    if frames
        .send(Frame::PathAnswer { addresses: ours })
        .await
        .is_err()
    {
        return;
    }
    if let Some(lane) = expected.meet(&theirs).await {
        paths.attach(lane);
    }
}
