//! The sessions of other computers that somebody here looks at.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::attention::Shown;
use crate::runtime::{Client, MAX_SESSIONS};
use crate::{
    Command, Error, Result,
    network::{LATE, RECONNECT_WAIT, TypingLine},
    protocol::ConnectionState,
    terminal::RemoteTerminal,
    text::Text,
};

mod connect;

const MAX_CLIENTS: usize = 64;

/// Every view that is open, and what each app shows now.
pub(in crate::runtime) struct Views {
    open: HashMap<Uuid, View>,
    shown: HashMap<Uuid, Shown>,
    /// The connections to the server so far. After a new one, every view that shows tries at once.
    link_connects: u64,
    next_reconnects: Instant,
    /// When a loss of a connection turns into the next kind.
    loss_turns: Option<Instant>,
}

/// How long a connection is gone, as far as the person notices it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::runtime) enum Loss {
    /// Most losses are over before anybody sees them.
    Brief,
    /// The session waits. What is typed goes in when the connection is back.
    Felt,
    /// What is typed now would come too late.
    Long,
}

impl Views {
    pub(in crate::runtime) fn new() -> Self {
        Self {
            open: HashMap::new(),
            shown: HashMap::new(),
            link_connects: 0,
            next_reconnects: Instant::now(),
            loss_turns: None,
        }
    }

    pub(in crate::runtime) fn get(&self, id: Uuid) -> Option<&View> {
        self.open.get(&id)
    }

    /// The session that a view follows, also while its connection comes back.
    pub(in crate::runtime) fn session(&self, id: Uuid) -> Option<&RemoteTerminal> {
        self.get(id)?.session()
    }

    pub(in crate::runtime) fn state(&self, id: Uuid) -> ConnectionState {
        let Some(view) = self.get(id) else {
            return ConnectionState::Offline;
        };
        if view.session().is_some() {
            return ConnectionState::Connected;
        }
        match view.phase {
            Phase::Blocked => ConnectionState::Blocked,
            _ if view.connects() => ConnectionState::Connecting,
            _ => ConnectionState::Offline,
        }
    }

    /// How long the connection of a session that shows is gone, while it can come back.
    pub(in crate::runtime) fn loss(&self, id: Uuid) -> Option<Loss> {
        let view = self.get(id).filter(|view| view.session().is_some())?;
        let loss = match view.link {
            Link::Open => None,
            Link::Lost(since) if since.elapsed() < LATE => Some(Loss::Brief),
            Link::Lost(since) if since.elapsed() < RECONNECT_WAIT => Some(Loss::Felt),
            Link::Lost(_) => Some(Loss::Long),
            Link::Paused => view.opening().is_none().then_some(Loss::Long),
        };
        loss.filter(|_| self.shows(id))
    }

    /// Whether a session waits for its connection, or for an answer over it.
    pub(in crate::runtime) fn waits(&self, id: Uuid) -> bool {
        self.get(id).is_some_and(|view| view.late.is_some()) || self.loss(id) == Some(Loss::Felt)
    }

    /// Whether a loss turned into the next kind since the last time.
    pub(in crate::runtime) fn losses_turned(&mut self) -> bool {
        let now = Instant::now();
        let turned = self.loss_turns.is_some_and(|at| at <= now);
        let views = self.open.values();
        self.loss_turns = views.filter_map(|view| view.loss_turns_after(now)).min();
        turned
    }

    pub(in crate::runtime) const fn loss_due(&self) -> Option<Instant> {
        self.loss_turns
    }

    /// What each client shows now.
    pub(in crate::runtime) fn shown(&self) -> impl Iterator<Item = (&Uuid, &Shown)> {
        self.shown
            .iter()
            .filter(|(_, shown)| !shown.lifetime.is_cancelled())
    }

    /// Whether any client displays this open view. Assume it does until the client reports otherwise.
    fn shows(&self, id: Uuid) -> bool {
        let key = id.to_string();
        self.get(id).is_some_and(|view| {
            view.clients.iter().any(|(client, lifetime)| {
                !lifetime.is_cancelled()
                    && self
                        .shown
                        .get(client)
                        .is_none_or(|shown| shown.ids.contains(&key))
            })
        })
    }

    fn reserve(&mut self, id: Uuid, incarnation: Option<Uuid>) -> Result<&mut View> {
        if self.open.len() >= MAX_SESSIONS && !self.open.contains_key(&id) {
            return Err(Error::Busy);
        }
        let view = self.open.entry(id).or_default();
        view.incarnation = view.incarnation.or(incarnation);
        Ok(view)
    }

    /// A client opens a view. Says whether it did not have it open before.
    fn join(&mut self, id: Uuid, incarnation: Option<Uuid>, client: &Client) -> Result<bool> {
        let view = self.reserve(id, incarnation)?;
        view.clients.retain(|_, token| !token.is_cancelled());
        if view.clients.len() >= MAX_CLIENTS && !view.clients.contains_key(&client.id) {
            return Err(Error::Busy);
        }
        let lifetime = client.lifetime.clone();
        let fresh = view.clients.insert(client.id, lifetime).is_none();
        self.tell_shown(id);
        Ok(fresh)
    }

    /// Its session sends no pictures while nobody shows it and nothing waits for it.
    fn tell_shown(&self, id: Uuid) {
        if let Some(view) = self.get(id)
            && let Some(session) = view.session()
        {
            session.show(view.busy() || self.shows(id));
        }
    }

    /// Lets go of a view that nobody has open and that has nothing to do. The commands that
    /// waited for it come back.
    fn settle(&mut self, id: Uuid) -> Option<Vec<Command>> {
        let view = self.get(id)?;
        if view.clients.is_empty() && !view.busy() {
            return Some(self.remove(id));
        }
        self.tell_shown(id);
        None
    }

    fn remove(&mut self, id: Uuid) -> Vec<Command> {
        self.open
            .remove(&id)
            .map_or_else(Vec::new, |mut view| view.finish_open())
    }

    /// Clients left. Says which views they had open.
    fn clients_left(&mut self) -> Vec<Uuid> {
        self.open
            .iter_mut()
            .filter_map(|(id, view)| {
                let before = view.clients.len();
                view.clients.retain(|_, token| !token.is_cancelled());
                (before != view.clients.len()).then_some(*id)
            })
            .collect()
    }

    /// Says which views follow a run of a session that is over.
    fn outdated(&mut self, current: &HashMap<Uuid, Uuid>) -> Vec<Uuid> {
        self.open
            .iter_mut()
            .filter_map(|(id, view)| {
                // A request from a link may precede the first listing. Once known, the
                // identity is fixed for the entire lifetime of this view.
                match current.get(id) {
                    Some(&run) if *view.incarnation.get_or_insert(run) == run => None,
                    _ => Some(*id),
                }
            })
            .collect()
    }

    /// A client says what it shows. Says which of its views have to connect now.
    fn see(&mut self, client: Uuid, shown: Shown) -> Vec<Uuid> {
        self.shown.insert(client, shown);
        let open = self.open.iter();
        let its = open.filter(|(_, view)| view.clients.contains_key(&client));
        its.map(|(id, _)| *id)
            .inspect(|id| self.tell_shown(*id))
            .filter(|id| self.due(*id))
            .collect()
    }

    pub(in crate::runtime) fn forget_shown(&mut self) {
        self.shown.retain(|_, shown| !shown.lifetime.is_cancelled());
    }

    /// Whether somebody looks at a view that nothing follows.
    fn due(&self, id: Uuid) -> bool {
        self.get(id).is_some_and(View::due) && self.shows(id)
    }

    /// Keeps the view until the command is done.
    pub(in crate::runtime) fn hold(&mut self, id: Uuid, command: &Command) {
        if let Some(view) = self.open.get_mut(&id) {
            view.actions.insert(command.request_id().to_owned());
        }
    }

    pub(in crate::runtime) fn retry_now(&mut self, id: Uuid) {
        if let Some(view) = self.open.get_mut(&id) {
            view.retry_now();
        }
    }

    pub(in crate::runtime) fn retry_all_now(&mut self) {
        for view in self.open.values_mut() {
            view.retry_now();
        }
    }

    fn server_connected(&mut self, connects: u64) {
        if self.link_connects == connects {
            return;
        }
        self.link_connects = connects;
        for id in self.open.keys().copied().collect::<Vec<_>>() {
            if self.shows(id) {
                self.retry_now(id);
            }
        }
    }

    /// The views that connect again, and when.
    fn waiting(&self, online: impl Fn(Uuid) -> bool) -> impl Iterator<Item = (Uuid, Instant)> {
        self.open.iter().filter_map(move |(&id, view)| {
            let Phase::Waiting(next) = view.phase else {
                return None;
            };
            (online(id) && (self.shows(id) || view.busy())).then_some((id, next))
        })
    }

    pub(in crate::runtime) fn close(&mut self) {
        self.open.clear();
    }
}

// A view survives a transport outage and ends when the terminal is replaced. The
// runtime applies changes one at a time. A hidden surface keeps its last screen. A
// standalone command owns only its outstanding work.
#[derive(Default)]
pub(in crate::runtime) struct View {
    incarnation: Option<Uuid>,
    clients: HashMap<Uuid, CancellationToken>,
    actions: HashSet<String>,
    session: Option<RemoteTerminal>,
    link: Link,
    /// Whether its session told about itself over this connection.
    heard: bool,
    /// Since when an answer over its connection is late. A loss that follows counts from then on.
    late: Option<Instant>,
    pub(in crate::runtime) direct: bool,
    phase: Phase,
    failures: u32,
    failure: crate::diagnostics::Repeats,
    problem: Option<Text>,
    /// What is typed into its session. It outlives each connection.
    typing: Arc<TypingLine>,
}

/// The connection of its session, as the session told last.
#[derive(Default, PartialEq, Eq)]
enum Link {
    #[default]
    Open,
    Lost(Instant),
    /// Nobody looked, so the session let it go.
    Paused,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Opening(Opening),
    Active(Instant),
    Waiting(Instant),
    Blocked,
}

struct Opening {
    attempt: Uuid,
    cancellation: CancellationToken,
    commands: Vec<Command>,
    handing_off: bool,
}

impl View {
    pub(in crate::runtime) fn instance(&self) -> Option<Uuid> {
        self.session.as_ref().map(|session| session.instance_id)
    }

    #[cfg(test)]
    pub(in crate::runtime) fn attempt(&self) -> Option<(Uuid, CancellationToken)> {
        self.opening()
            .map(|opening| (opening.attempt, opening.cancellation.clone()))
    }

    /// Why its session does not show.
    pub(in crate::runtime) fn problem(&self) -> Option<Text> {
        self.problem.clone().filter(|_| !self.connects())
    }

    /// Whether it says that it connects. While Kodosi only tries again by itself, it goes on saying
    /// why the try before did not work.
    fn connects(&self) -> bool {
        self.opening().is_some_and(|opening| {
            self.problem.is_none() || self.failures == 0 || !opening.commands.is_empty()
        })
    }

    fn session(&self) -> Option<&RemoteTerminal> {
        self.session.as_ref().filter(|session| !session.is_closed())
    }

    /// Its session while the connection to the other computer stands.
    pub(in crate::runtime) fn streaming(&self) -> Option<&RemoteTerminal> {
        self.session().filter(|_| self.link == Link::Open)
    }

    /// Whether nothing follows the session now, not even a connection that comes back soon.
    pub(in crate::runtime) fn rests(&self) -> bool {
        self.session().is_none() || self.link == Link::Paused
    }

    /// Its session tells about itself. Says whether it did so before over this connection.
    pub(in crate::runtime) fn hears_again(&mut self) -> bool {
        std::mem::replace(&mut self.heard, true)
    }

    fn loss_turns_after(&self, now: Instant) -> Option<Instant> {
        let Link::Lost(since) = self.link else {
            return None;
        };
        let turns = [LATE, RECONNECT_WAIT].map(|loss| since + loss);
        turns.into_iter().find(|at| *at > now)
    }

    /// Its session tells whether an answer over the connection is late.
    pub(in crate::runtime) fn set_late(&mut self, late: bool) {
        self.late = late.then(|| Instant::now() - LATE);
    }

    fn linked(&mut self, link: Link) {
        self.link = link;
        self.heard = false;
        self.late = None;
        self.direct = false;
    }

    fn opening(&self) -> Option<&Opening> {
        match &self.phase {
            Phase::Opening(opening) => Some(opening),
            _ => None,
        }
    }

    fn finish_open(&mut self) -> Vec<Command> {
        if let Phase::Opening(opening) = std::mem::take(&mut self.phase) {
            opening.cancellation.cancel();
            return opening.commands;
        }
        Vec::new()
    }

    fn busy(&self) -> bool {
        !self.actions.is_empty()
            || self.opening().is_some_and(|opening| {
                opening
                    .commands
                    .iter()
                    .any(|command| !matches!(command, Command::OpenRemote { .. }))
            })
    }

    fn due(&self) -> bool {
        matches!(self.phase, Phase::Idle | Phase::Active(_)) && self.rests()
    }

    fn failed(&mut self) {
        self.failures = self.failures.saturating_add(1);
        self.wait();
    }

    fn wait(&mut self) {
        let delay = crate::network::stagger(Duration::from_millis(250 << self.failures.min(7)));
        self.phase = Phase::Waiting(Instant::now() + delay);
    }

    fn retry_now(&mut self) {
        if let Phase::Waiting(next) = &mut self.phase {
            *next = Instant::now();
            self.failures = 0;
        }
    }

    fn disconnect(&mut self) {
        if let Some(session) = self.session.take() {
            session.disconnect();
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.disconnect();
        if let Phase::Opening(opening) = &self.phase {
            opening.cancellation.cancel();
        }
    }
}
