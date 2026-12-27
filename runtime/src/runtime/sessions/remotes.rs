//! The sessions of other computers in the list, and commands for those computers.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    time::Duration,
};

use uuid::Uuid;

use super::{
    entry::describe,
    views::{Loss, View},
    windows::Window,
};
use crate::runtime::Runtime;
use crate::{
    Command, Error, EventBody, Result, names,
    network::{self, RemoteSession, TerminalNotice, TerminalStatus},
    protocol::{Joined, Reply, SessionDetail, SessionEntry, SessionKind, SessionStatus},
    terminal::{ProgramState, TerminalMetadata},
};

const STARTING: Duration = Duration::from_secs(20);

/// What this device knows of a session on another computer. Its entry is put together from this.
pub(in crate::runtime) struct Remote {
    /// What the server says about it.
    pub(in crate::runtime) listed: RemoteSession,
    /// Its first id. By that it stands among the others, also after its computer started again.
    pub(in crate::runtime) place: Uuid,
    /// What it last said itself, or what was known when its view opened.
    pub(in crate::runtime) record: TerminalMetadata,
    pub(in crate::runtime) joined: Option<Joined>,
    pub(in crate::runtime) window: Window,
}

impl Remote {
    pub(in crate::runtime) fn new(
        listed: RemoteSession,
        place: Uuid,
        before: Option<Self>,
    ) -> Self {
        let run = listed.incarnation_id;
        let Some(before) = before.filter(|before| before.listed.incarnation_id == run) else {
            return Self {
                listed,
                place,
                record: TerminalMetadata::default(),
                joined: None,
                window: Window::default(),
            };
        };
        let mut remote = Self { listed, ..before };
        if !remote.listed.online && remote.listed.status.is_none() {
            remote.listed.status = before.listed.status;
        }
        remote
    }
}

/// The sessions of other computers.
#[derive(Default)]
pub(in crate::runtime) struct Remotes {
    known: HashMap<Uuid, Remote>,
    /// The ones that start there for somebody here, until the server lists them.
    starting: HashMap<Uuid, Starting>,
    /// The connection to the server on which it listed them last.
    listed_on: Option<u64>,
}

impl Remotes {
    /// Whether the server listed them on this connection. Without a connection it did not.
    pub(in crate::runtime) fn is_listed_on(&self, connection: Option<u64>) -> bool {
        connection.is_some() && self.listed_on == connection
    }

    pub(in crate::runtime) fn get(&self, id: Uuid) -> Option<&Remote> {
        self.known.get(&id)
    }

    pub(in crate::runtime) fn get_mut(&mut self, id: Uuid) -> Option<&mut Remote> {
        self.known.get_mut(&id)
    }

    pub(in crate::runtime) fn all(&self) -> impl Iterator<Item = &Remote> {
        self.known.values()
    }

    pub(in crate::runtime) fn has(&self, id: Uuid) -> bool {
        self.known.contains_key(&id)
    }

    /// Keeps a session that a link opened before the server listed it.
    pub(in crate::runtime) fn meet(&mut self, session: &RemoteSession) {
        if !self.has(session.id) {
            self.know(Remote::new(session.clone(), session.id, None));
        }
    }

    pub(in crate::runtime) fn know(&mut self, remote: Remote) {
        self.known.insert(remote.listed.id, remote);
    }

    pub(in crate::runtime) fn forget(&mut self, id: Uuid) {
        self.known.remove(&id);
    }

    /// The run of a session, as the server lists it.
    pub(in crate::runtime) fn run(&self, id: Uuid) -> Option<Uuid> {
        Some(self.get(id)?.listed.incarnation_id)
    }

    pub(in crate::runtime) fn is_online(&self, id: Uuid) -> bool {
        self.get(id).is_none_or(|remote| remote.listed.online)
    }

    /// Calls the person's other computers what their devices are called.
    pub(in crate::runtime) fn name_own_computers(&mut self, devices: &BTreeMap<String, String>) {
        for remote in self.known.values_mut() {
            if let Some(name) = devices.get(&remote.listed.host_device_id) {
                remote.listed.host_name.clone_from(name);
            }
        }
    }

    pub(in crate::runtime) fn offline(&self, id: Uuid) -> Error {
        self.get(id).map_or(Error::NotFound, |remote| {
            Error::Text(text!(
                "{computer} is offline.",
                computer = &remote.listed.host_name
            ))
        })
    }
}

/// Distinguish computers with the same name on one account.
fn tell_computers_apart(remotes: &mut [RemoteSession]) {
    let mut people = HashMap::<String, BTreeMap<String, String>>::new();
    for remote in remotes.iter() {
        let computers = people.entry(remote.owner_user_id.clone()).or_default();
        computers.insert(remote.host_device_id.clone(), remote.host_name.clone());
    }
    for computers in people.values_mut() {
        names::tell_apart(computers.iter_mut().map(|(id, name)| (id.as_str(), name)));
    }
    for remote in remotes {
        let name = people[&remote.owner_user_id].get(&remote.host_device_id);
        remote.host_name = name.cloned().unwrap_or_default();
    }
}

struct Starting {
    answer: EventBody,
    until: tokio::time::Instant,
    opens_chat: bool,
}

impl Runtime {
    pub(in crate::runtime) fn replace_remotes(&mut self, remotes: Vec<RemoteSession>) {
        let mut remotes = self.end_orphaned_publications(remotes);
        tell_computers_apart(&mut remotes);
        self.server_listed(&remotes);
        let desired = remotes
            .iter()
            .map(|entry| (entry.id, entry.incarnation_id))
            .collect::<HashMap<_, _>>();
        let returned = remotes
            .iter()
            .filter(|remote| remote.online && !self.remotes.is_online(remote.id))
            .map(|remote| remote.id)
            .collect::<Vec<_>>();
        self.forget_outdated_views(&desired);
        let known = &self.remotes.known;
        self.inputs.retain(|id| {
            known
                .get(id)
                .is_some_and(|old| desired.get(id) == Some(&old.listed.incarnation_id))
        });
        let marked = remotes
            .iter()
            .filter(|remote| remote.marked_unread)
            .map(|remote| remote.id.to_string())
            .collect();
        let connection = self.network.link().connects();
        let live = self.remotes.listed_on.replace(connection) == Some(connection);
        let looked = if live {
            self.watched()
        } else {
            BTreeSet::new()
        };
        self.unread.listed(marked, &looked);
        let remotes = remotes
            .into_iter()
            .filter(|entry| !self.here.serves(&entry.id))
            .collect::<Vec<_>>();
        for remote in remotes
            .iter()
            .filter(|remote| remote.online && !remote.dosi)
        {
            if self.owns(remote) {
                self.attention
                    .report(&remote.id.to_string(), remote.status.as_ref(), live);
            }
        }
        let mut known = std::mem::take(&mut self.remotes.known);
        for listed in remotes {
            let earlier = listed.restored_from.and_then(|id| known.get(&id));
            let place = earlier
                .filter(|earlier| earlier.listed.host_device_id == listed.host_device_id)
                .map_or(listed.id, |earlier| earlier.place);
            let before = known.remove(&listed.id);
            self.remotes.know(Remote::new(listed, place, before));
        }
        self.remotes.name_own_computers(&self.lists.device_names());
        for id in returned {
            self.views.retry_now(id);
        }
        self.publish_catalog();
        self.started_remotes();
    }

    pub(in crate::runtime) fn started_remotes(&mut self) {
        let now = tokio::time::Instant::now();
        let shown = self
            .remotes
            .starting
            .iter()
            .filter(|(id, starting)| {
                starting.until <= now
                    || self
                        .remotes
                        .get(**id)
                        .is_some_and(|remote| remote.listed.online)
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in shown {
            if let Some(starting) = self.remotes.starting.remove(&id) {
                if starting.opens_chat {
                    let session = id.to_string();
                    self.faces.prepare_chat(&session);
                    self.faces.prepared(&session);
                    self.publish_catalog();
                }
                self.emit(starting.answer);
            }
        }
    }

    pub(in crate::runtime) fn terminal_changed(&mut self, notice: TerminalNotice) {
        let id = notice.session;
        let live = self.remotes.listed_on == Some(self.network.link().connects());
        let Some(listed) = self
            .remotes
            .get_mut(id)
            .map(|remote| &mut remote.listed)
            .filter(|listed| listed.incarnation_id == notice.incarnation)
        else {
            return;
        };
        let returned = notice.online && !listed.online;
        listed.online = notice.online;
        if notice.online {
            listed.status = notice.status;
        }
        listed.hidden &= !notice.online;
        if notice.online && self.scope.user.as_ref() == Some(&listed.owner_user_id) {
            self.attention
                .report(&id.to_string(), listed.status.as_ref(), live);
        }
        self.started_remotes();
        if returned {
            self.views.retry_now(id);
        }
        self.publish_catalog();
    }

    pub(in crate::runtime) fn owns(&self, listed: &RemoteSession) -> bool {
        self.scope.user.as_ref() == Some(&listed.owner_user_id)
    }

    /// A short loss of the connection is no news, whichever side it comes from.
    pub(super) fn remote_status(&self, id: Uuid, online: bool) -> SessionStatus {
        match self.views.loss(id) {
            Some(Loss::Brief | Loss::Felt) => SessionStatus::Running,
            _ if !online => SessionStatus::Offline,
            Some(Loss::Long) => SessionStatus::Reconnecting,
            None => SessionStatus::Running,
        }
    }

    fn end_orphaned_publications(&mut self, remotes: Vec<RemoteSession>) -> Vec<RemoteSession> {
        let Some(identity) = self.network.identity() else {
            return remotes;
        };
        let (orphaned, remotes): (Vec<_>, Vec<_>) = remotes.into_iter().partition(|remote| {
            remote.host_device_id == identity.device_id && !self.here.serves(&remote.id)
        });
        for remote in orphaned {
            // The server ends an earlier session itself, when the one that goes on from it is there.
            if remote.owner_user_id == identity.user_id && !self.goes_on_from(remote.id) {
                self.end_publication(remote.id, remote.incarnation_id);
            }
        }
        remotes
    }

    /// Ends a session at the server that this computer does not have any more.
    pub(in crate::runtime) fn end_publication(&mut self, id: Uuid, run: Uuid) {
        if self.publications.unpublishes(id) || self.job_capacity().is_err() {
            return;
        }
        self.publications.unpublish(id);
        self.ask_server(
            move |network| async move { network.end_hosted(id, run).await },
            move |runtime, result| runtime.unpublished(id, result),
        );
    }

    pub(in crate::runtime) fn unpublished(&mut self, id: Uuid, result: network::Result<()>) {
        if let Err(error) = &result {
            tracing::debug!(%id, %error, "session retirement deferred");
        }
        self.publications.unpublished(id, result.is_ok());
    }

    pub(in crate::runtime) fn remote_entry(&self, remote: &Remote) -> SessionEntry {
        let listed = &remote.listed;
        let view = self.views.get(listed.id);
        let streaming = view.filter(|view| view.streaming().is_some());
        let mut entry = SessionEntry {
            id: listed.id.to_string(),
            incarnation_id: listed.incarnation_id.to_string(),
            kind: SessionKind::Remote,
            name: listed.name.clone(),
            owner_user_id: Some(listed.owner_user_id.clone()),
            owner_name: Some(listed.owner_name.clone()),
            host_device_id: Some(listed.host_device_id.clone()),
            host_name: Some(listed.host_name.clone()),
            is_owner: self.owns(listed),
            status: self.remote_status(listed.id, listed.online),
            connection_state: self.views.state(listed.id),
            stalled: self.views.waits(listed.id),
            direct: streaming.is_some_and(|view| view.direct),
            hidden: listed.hidden && !listed.online,
            message: view.and_then(View::problem),
            project_id: listed.project_id.map(|id| id.to_string()),
            project_name: listed.project_name.clone(),
            shared_with: listed.shared_with.clone(),
            restored_from: listed.restored_from.map(|id| id.to_string()),
            joined: remote.joined.clone(),
            window: remote.window.state.clone(),
            dosi: listed.dosi,
            ..SessionEntry::default()
        };
        describe(&mut entry, self.present_record(remote));
        entry
    }

    /// Until the session of a new view speaks itself, its entry goes on saying what is known.
    pub(in crate::runtime) fn start_from_known(&mut self, id: Uuid) {
        let known = self.remotes.get(id).map(|remote| self.known_record(remote));
        if let Some((remote, known)) = self.remotes.get_mut(id).zip(known) {
            remote.record = known;
        }
    }

    /// What its computer tells about the person's own session. Nobody tells about a friend's.
    fn detail_of(&self, listed: &RemoteSession) -> Option<&SessionDetail> {
        self.details.told(listed).filter(|_| self.owns(listed))
    }

    /// A session's own words while a view follows them. Otherwise its computer tells about it and
    /// the server says what runs there, and the last title and face stay only with their program.
    fn known_record(&self, remote: &Remote) -> TerminalMetadata {
        let Remote { listed, record, .. } = remote;
        let mut record = record.clone();
        let view = self.views.get(listed.id);
        if view.is_some_and(|view| !view.rests()) {
            return record;
        }
        if let Some(told) = self.detail_of(listed) {
            if told.working_dir.is_some() {
                record.directory.clone_from(&told.working_dir);
            }
            record.repository_dir.clone_from(&told.repository_dir);
            record.title.clone_from(&told.summary);
            record.program.clone_from(&told.program);
            record.face = told.face;
        }
        let shared = listed.status.as_ref();
        if shared.is_some_and(|status| status.program != record.program) {
            (record.title, record.face) = (None, None);
        }
        record.connected_users.clear();
        record.program = shared.and_then(|status| status.program.clone());
        record.account = shared.and_then(|status| status.account);
        record.status = shared.and_then(TerminalStatus::program_status);
        record.helpers = shared.map_or(0, |status| status.helpers);
        record.settings = None;
        record.pending = None;
        record
    }

    /// What of it still holds. While its computer is away, a session shows what it said last, but
    /// nothing works there.
    fn present_record(&self, remote: &Remote) -> TerminalMetadata {
        let listed = &remote.listed;
        let viewed = self.views.session(listed.id).is_some();
        let mut record = self.known_record(remote);
        if !viewed {
            record.context = None;
            record.canvas = None;
            record.face = record.face.filter(|_| self.detail_of(listed).is_some());
            record.screen_available = false;
        }
        if !viewed || !listed.online {
            record.stopped = false;
            record.changes = None;
        }
        if !listed.online {
            record.connected_users.clear();
            record.status = record
                .status
                .filter(|status| status.state != ProgramState::Working);
            record.helpers = 0;
        }
        record
    }
}

impl Runtime {
    pub(in crate::runtime) fn ask_computer(
        &mut self,
        command: &Command,
        computer: String,
    ) -> Result<()> {
        if !command.runs_on_other_computers() {
            return Err(Error::Refused(text!("Do this on the computer itself.")));
        }
        self.job_capacity()?;
        let network = self.network.clone();
        let (asked, request) = (computer.clone(), command.clone());
        let asking = async move {
            let answer = network.ask_computer(&asked, &request).await;
            answer.map_err(Error::from)
        };
        self.spawn_for(command, asking, move |runtime, command, answer| {
            runtime.asked(command, &computer, answer)
        });
        Ok(())
    }

    fn asked(&mut self, command: &Command, computer: &str, answer: EventBody) -> Result<()> {
        if answer.request_id() != Some(command.request_id()) || !answer.is_answer() {
            return Err(Error::Text(crate::error::other_version()));
        }
        if let (Command::KeepAwake { keep_awake, .. }, EventBody::CommandDone { .. }) =
            (command, &answer)
        {
            self.kept_awake(computer, *keep_awake);
        }
        let started = match &answer {
            EventBody::CommandResult {
                reply: Reply::Created { session_id },
                ..
            } => Uuid::parse_str(session_id).ok(),
            _ => None,
        };
        match started {
            Some(id) => {
                self.remotes.starting.insert(
                    id,
                    Starting {
                        answer,
                        until: tokio::time::Instant::now() + STARTING,
                        opens_chat: matches!(command, Command::CreateSession { agent: Some(agent), .. } if agent.chat == Some(true)),
                    },
                );
                self.started_remotes();
            }
            None => self.emit(answer),
        }
        Ok(())
    }
}
