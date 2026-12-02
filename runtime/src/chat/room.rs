use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use base64::Engine as _;
use bytes::Bytes;
use serde_json::Value;
use tokio::{
    sync::{Semaphore, mpsc, oneshot, watch},
    time::Instant,
};

use super::{
    ChatFrame, ChatPerson, ChatRequest, MOST_MESSAGE, MOST_QUEUED,
    agent::{self, Agent, Stop},
    mention::{Message, Peer, Peers},
    state::{Chat, ends_of},
};
use crate::{
    canvas::{PART_BYTES, PIPE_QUEUE, PipeEnds},
    terminal::{AgentRuns, Attached, ChatAgent, TerminalFace, keep_file, picture_part},
    text::Text,
};

const JOBS: usize = 256;
/// The parts of pictures that one viewer waits for at once: more than a device asks for, so that
/// its other requests never wait behind its pictures, and well within its queue of frames.
const MOST_PICTURES_AT_ONCE: usize = 8;
/// Disconnect timeout: an active link immediately re-issues long-poll requests (which return
/// within `link::HOLD`), so 45 seconds of silence means the link is gone.
const SILENCE: Duration = Duration::from_secs(45);
/// Grace period for a link to reconnect after its active long-poll connection drops.
const GRACE: Duration = Duration::from_secs(3);
const MOST_DECISIONS: usize = 32;
/// The messages whose ids the chat keeps once it took them, more than it queues.
const MOST_TAKEN: usize = 64;

pub(super) enum Job {
    Attach {
        person: ChatPerson,
        reply: oneshot::Sender<PipeEnds>,
    },
    Request {
        viewer: u64,
        request: ChatRequest,
        /// The pictures and files that came with a message, which the room saves once it takes
        /// the message, or why the message cannot have them.
        attached: Result<Attached, Text>,
    },
    Detach {
        viewer: u64,
    },
    /// Replies `false` if `link` is not the active link for this chat.
    Events {
        link: String,
        /// Monotonic batch sequence number used to ignore retried batches.
        batch: u64,
        events: Vec<Value>,
        /// The process session of the program that sent them.
        process_session: Option<u32>,
        reply: oneshot::Sender<bool>,
    },
    /// The process session of the terminal's own program.
    #[cfg(unix)]
    Terminal {
        process_session: u32,
    },
    /// The session opens in the chat of the agent with this name, once it reports.
    Opens {
        agent: Option<&'static str>,
    },
    Ask {
        link: String,
        ask: String,
        reply: oneshot::Sender<Asked>,
    },
    /// Replies `None` if `link` is not the active link for this chat.
    Next {
        link: String,
        reply: oneshot::Sender<Option<Vec<Value>>>,
    },
    Gone {
        link: String,
    },
    Conversation {
        reply: oneshot::Sender<Option<String>>,
    },
    /// The conversation that an agent's terminal app shows, as the program of the terminal reports
    /// it, which has no chat.
    AppShows {
        conversation: Option<String>,
        process_session: Option<u32>,
    },
    AppConversation {
        reply: oneshot::Sender<Option<String>>,
    },
    Change {
        line: String,
        reply: oneshot::Sender<bool>,
    },
}

pub(super) enum Asked {
    Decision(Value),
    Closed,
}

#[derive(Clone)]
pub(crate) struct ChatHandle {
    jobs: mpsc::Sender<Job>,
    linked: watch::Receiver<Option<ChatAgent>>,
}

impl ChatHandle {
    /// The chat of the session `id`, whose agent can reach the agents of `peers` but its own,
    /// which keeps the pictures and files of its messages in the folder `files`, and the pictures
    /// that it shows in the folder `pictures`.
    pub(super) fn spawn(
        id: String,
        peers: Option<watch::Receiver<Peers>>,
        files: Option<PathBuf>,
        pictures: Option<PathBuf>,
    ) -> Self {
        let (jobs, receiver) = mpsc::channel(JOBS);
        let (linked, linking) = watch::channel(None);
        let mut room = Room {
            id,
            peers,
            files,
            pictures,
            jobs: receiver,
            own: jobs.downgrade(),
            linked,
            chat: Chat::at_home(
                kodosi_os::fs::home_dir()
                    .ok()
                    .and_then(|home| home.into_os_string().into_string().ok()),
            ),
            agent: None,
            link: None,
            process_session: None,
            opens: None,
            shown: None,
            heard: 0,
            seen: Instant::now(),
            gone: None,
            poll: None,
            commands: Vec::new(),
            waits: HashMap::new(),
            decisions: HashMap::new(),
            viewers: HashMap::new(),
            made: 0,
            taken: VecDeque::new(),
        };
        room.know_peers();
        tokio::spawn(room.run());
        Self {
            jobs,
            linked: linking,
        }
    }

    pub(super) fn jobs(&self) -> mpsc::WeakSender<Job> {
        self.jobs.downgrade()
    }

    /// Reports the agent linked to the chat, or `None` when no agent is linked.
    pub(crate) fn linked(&self) -> watch::Receiver<Option<ChatAgent>> {
        self.linked.clone()
    }

    /// Returns the active conversation ID for agents whose session is tracked only by the chat
    /// adapter (such as Codex and Antigravity).
    pub(crate) async fn conversation(&self) -> Option<String> {
        let (reply, conversation) = oneshot::channel();
        self.jobs.send(Job::Conversation { reply }).await.ok()?;
        conversation.await.ok().flatten()
    }

    /// The conversation that the agent's terminal app shows, as the terminal's own program reported
    /// it. Only a restart of that app reads it.
    pub(crate) async fn app_conversation(&self) -> Option<String> {
        let (reply, conversation) = oneshot::channel();
        self.jobs.send(Job::AppConversation { reply }).await.ok()?;
        conversation.await.ok().flatten()
    }

    /// The terminal's own program started with this process session.
    #[cfg(unix)]
    pub(crate) async fn runs_in(&self, process_session: u32) {
        self.jobs.send(Job::Terminal { process_session }).await.ok();
    }

    /// The session opens in the chat of `agent` once that agent reports to it, as the person
    /// chose for the agent that the session starts. `None` leaves each agent's own face.
    pub(crate) async fn opens_in(&self, agent: Option<&'static str>) {
        self.jobs.send(Job::Opens { agent }).await.ok();
    }

    /// Gives the link of the agent a change of its settings or of the name of its conversation,
    /// as the agent's command line. False when no link that takes the change reports.
    pub(crate) async fn change(&self, line: String) -> bool {
        let (reply, taken) = oneshot::channel();
        if self.jobs.send(Job::Change { line, reply }).await.is_err() {
            return false;
        }
        taken.await.unwrap_or(false)
    }

    /// Opens the chat for a view of `person`, who is named `name`.
    pub(crate) async fn attach(&self, person: String, name: String) -> Result<PipeEnds, Text> {
        let closed = || text!("The session of this chat closed.");
        let (reply, ends) = oneshot::channel();
        let person = ChatPerson { id: person, name };
        self.jobs
            .send(Job::Attach { person, reply })
            .await
            .map_err(|_| closed())?;
        ends.await.map_err(|_| closed())
    }
}

struct Viewer {
    person: ChatPerson,
    frames: mpsc::Sender<Vec<u8>>,
}

struct Room {
    /// The session's ID.
    id: String,
    peers: Option<watch::Receiver<Peers>>,
    files: Option<PathBuf>,
    pictures: Option<PathBuf>,
    jobs: mpsc::Receiver<Job>,
    own: mpsc::WeakSender<Job>,
    linked: watch::Sender<Option<ChatAgent>>,
    chat: Chat,
    agent: Option<Box<dyn Agent>>,
    link: Option<String>,
    /// The process session of the terminal's own program, where the session's agent runs.
    process_session: Option<u32>,
    /// The agent whose chat the session opens in.
    opens: Option<&'static str>,
    shown: Option<String>,
    /// Last processed batch sequence number for the active link.
    heard: u64,
    seen: Instant,
    gone: Option<Instant>,
    poll: Option<oneshot::Sender<Option<Vec<Value>>>>,
    commands: Vec<Value>,
    waits: HashMap<String, oneshot::Sender<Asked>>,
    /// User decisions buffered until the agent's `/v1/ask` request arrives.
    decisions: HashMap<String, Value>,
    viewers: HashMap<u64, Viewer>,
    made: u64,
    /// The ids of the messages that the chat took lately, so that one sent again is taken once.
    taken: VecDeque<String>,
}

impl Room {
    async fn run(mut self) {
        loop {
            let check = self.check_at();
            tokio::select! {
                job = self.jobs.recv() => match job {
                    Some(job) => self.handle(job).await,
                    None => return,
                },
                () = async {
                    match check {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => self.lose(),
                changed = changed(self.peers.as_mut()) => {
                    if changed {
                        self.know_peers();
                    } else {
                        self.peers = None;
                    }
                }
            }
            self.tell();
        }
    }

    /// Shows the agents of other sessions that this session's agent can reach now.
    fn know_peers(&mut self) {
        let Some(peers) = &mut self.peers else {
            return;
        };
        let shown = peers
            .borrow_and_update()
            .iter()
            .filter(|peer| peer.shown.terminal != self.id)
            .map(|peer| peer.shown.clone())
            .collect();
        self.chat.set_peers(shown);
    }

    fn peers(&self) -> Vec<Peer> {
        self.peers.as_ref().map_or_else(Vec::new, |peers| {
            peers
                .borrow()
                .iter()
                .filter(|peer| peer.shown.terminal != self.id)
                .cloned()
                .collect()
        })
    }

    fn check_at(&self) -> Option<Instant> {
        if self.link.is_none() || !self.is_linked() {
            return None;
        }
        let silent = self.seen + SILENCE;
        Some(self.gone.map_or(silent, |gone| silent.min(gone + GRACE)))
    }

    async fn handle(&mut self, job: Job) {
        match job {
            Job::Attach { person, reply } => self.attach(person, reply),
            Job::Request {
                viewer,
                request,
                attached,
            } => self.request(viewer, request, attached).await,
            Job::Detach { viewer } => {
                self.viewers.remove(&viewer);
            }
            Job::Events {
                link,
                batch,
                events,
                process_session,
                reply,
            } => {
                let greeting = events
                    .iter()
                    .find(|event| event.get("k").and_then(Value::as_str) == Some("hello"));
                // A program can move its process session into a background job that a daemon
                // runs. The job keeps the terminal's environment, but the terminal no longer shows
                // it.
                let in_terminal = self
                    .process_session
                    .zip(process_session)
                    .is_none_or(|(own, sender)| own == sender);
                if let Some(greeting) = greeting
                    && self.link.as_deref() != Some(&link)
                    && in_terminal
                {
                    self.follow(link.clone(), greeting);
                }
                let ours = self.hears(&link);
                let _ = reply.send(ours);
                if !ours || batch <= self.heard {
                    return;
                }
                self.heard = batch;
                for event in &events {
                    let closed = self
                        .agent
                        .as_mut()
                        .map_or_default(|agent| agent.apply(&mut self.chat, event));
                    self.close(closed);
                }
                if !self.is_linked() {
                    self.link = None;
                    self.poll = None;
                }
            }
            Job::Ask { link, ask, reply } => {
                self.hears(&link);
                if let Some(decision) = self.decisions.remove(&ask) {
                    drop(reply.send(Asked::Decision(decision)));
                } else if self.chat.asks().iter().any(|open| open.id == ask) {
                    self.waits.insert(ask, reply);
                } else {
                    drop(reply.send(Asked::Closed));
                }
            }
            Job::Next { link, reply } => {
                if self.hears(&link) {
                    self.poll = Some(reply);
                } else {
                    drop(reply.send(None));
                }
            }
            Job::Gone { link } => {
                if self.link.as_deref() == Some(&link) {
                    self.gone = Some(Instant::now());
                }
            }
            Job::Conversation { reply } => {
                let conversation = self
                    .agent
                    .as_ref()
                    .filter(|agent| agent.is_linked())
                    .and_then(|agent| agent.conversation())
                    .map(str::to_owned);
                drop(reply.send(conversation));
            }
            Job::AppConversation { reply } => drop(reply.send(self.shown.clone())),
            Job::AppShows {
                conversation,
                process_session,
            } => {
                if self
                    .process_session
                    .zip(process_session)
                    .is_none_or(|(own, sender)| own == sender)
                {
                    self.shown = conversation;
                }
            }
            #[cfg(unix)]
            Job::Terminal { process_session } => self.process_session = Some(process_session),
            Job::Opens { agent } => self.opens = agent,
            Job::Change { line, reply } => {
                let command = self
                    .agent
                    .as_mut()
                    .filter(|agent| agent.is_linked())
                    .and_then(|agent| agent.change(&line));
                let _ = reply.send(command.is_some());
                self.commands.extend(command);
            }
        }
    }

    fn follow(&mut self, link: String, greeting: &Value) {
        let name = greeting
            .get("agent")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if self.agent.as_ref().is_none_or(|agent| agent.name() != name) {
            let Some(agent) = agent::named(name) else {
                return;
            };
            self.lose();
            self.chat.reset();
            self.chat.set_commands([]);
            self.chat.set_settings([]);
            self.agent = Some(agent);
        } else if let Some(agent) = &mut self.agent {
            agent.relinked(&mut self.chat);
        }
        self.link = Some(link);
        self.heard = 0;
        self.poll = None;
    }

    fn is_linked(&self) -> bool {
        self.agent.as_ref().is_some_and(|agent| agent.is_linked())
    }

    /// Records activity from `link` and returns `true` if it is the active link.
    /// Restores the agent via `back` in case it timed out while suspended rather than exiting.
    fn hears(&mut self, link: &str) -> bool {
        if self.link.as_deref() != Some(link) {
            return false;
        }
        self.seen = Instant::now();
        self.gone = None;
        if let Some(agent) = &mut self.agent {
            agent.back(&mut self.chat);
        }
        true
    }

    fn lose(&mut self) {
        self.poll = None;
        let closed = self
            .agent
            .as_mut()
            .map_or_default(|agent| agent.lost(&mut self.chat));
        self.close(closed);
    }

    fn close(&mut self, asks: Vec<String>) {
        for ask in asks {
            self.decisions.remove(&ask);
            if let Some(wait) = self.waits.remove(&ask) {
                drop(wait.send(Asked::Closed));
            }
        }
    }

    async fn request(
        &mut self,
        viewer: u64,
        request: ChatRequest,
        attached: Result<Attached, Text>,
    ) {
        if let ChatRequest::Send { id, text, .. } = request {
            let taken = match attached {
                _ if self.taken.contains(&id) => Ok(()),
                Ok(attached) => self.message(viewer, &text, attached).await,
                Err(refusal) => Err(refusal),
            };
            if taken.is_ok() && !self.taken.contains(&id) {
                if self.taken.len() == MOST_TAKEN {
                    self.taken.pop_front();
                }
                self.taken.push_back(id.clone());
            }
            self.reply(
                viewer,
                &ChatFrame::Sent {
                    id,
                    refusal: taken.err(),
                },
            );
            return;
        }
        self.act(viewer, request);
    }

    /// Queues the message of `viewer`, and saves its pictures and files in the session's folder
    /// only once the chat takes the message.
    async fn message(&mut self, viewer: u64, text: &str, attached: Attached) -> Result<(), Text> {
        let full = || {
            text!(
                "The agent already has {most} messages waiting. Send this one once it has read one.",
                most = MOST_QUEUED,
            )
        };
        if !self.is_linked() {
            return Err(text!(
                "The agent takes no messages now. Send it again once it is back."
            ));
        }
        if self.chat.is_full() {
            return Err(full());
        }
        let (pictured, files) = match self.files.clone() {
            Some(folder) if !attached.pictures.is_empty() || !attached.files.is_empty() => {
                let kept = tokio::task::spawn_blocking(move || keep(&folder, attached))
                    .await
                    .ok()
                    .flatten()
                    .ok_or_else(|| {
                        text!("Kodosi could not keep the files of this message. Send it again.")
                    })?;
                for (name, size) in kept.sizes {
                    self.chat.know_size(name, size);
                }
                (kept.pictures, kept.files)
            }
            _ => (Vec::new(), Vec::new()),
        };
        let text = text.trim();
        if text.is_empty() && pictured.is_empty() && files.is_empty() {
            return Ok(());
        }
        let peers = self.peers();
        let by = self
            .viewers
            .get(&viewer)
            .map(|viewer| viewer.person.clone());
        let message = Message::naming(ends_of(text, MOST_MESSAGE), &peers).with_files(&files);
        let id = self.chat.queue(message, by, pictured).ok_or_else(full)?;
        if let Some(agent) = &mut self.agent {
            if !agent.takes(text) {
                self.chat.in_terminal(&id);
            }
            agent.retry();
        }
        Ok(())
    }

    /// Gives `frame` to `viewer` alone.
    fn reply(&self, viewer: u64, frame: &ChatFrame) {
        if let Some(viewer) = self.viewers.get(&viewer) {
            drop(viewer.frames.try_send(encoded(frame)));
        }
    }

    fn act(&mut self, viewer: u64, request: ChatRequest) {
        let peers = match &request {
            ChatRequest::HandOff { .. } => self.peers(),
            _ => Vec::new(),
        };
        let Some(agent) = &mut self.agent else {
            return;
        };
        let by = self
            .viewers
            .get(&viewer)
            .map(|viewer| viewer.person.clone());
        match request {
            ChatRequest::Send { .. } | ChatRequest::Picture { .. } => {}
            ChatRequest::HandOff { terminal } => {
                let Some(peer) = peers.iter().find(|peer| peer.shown.terminal == terminal) else {
                    return;
                };
                if agent.is_linked()
                    && self
                        .chat
                        .queue(Message::handing(peer), by, Vec::new())
                        .is_some()
                {
                    agent.retry();
                }
            }
            ChatRequest::Unqueue { id } => {
                if !agent.has(&id) {
                    self.chat.unqueue(&id);
                }
            }
            ChatRequest::Answer { ask, answer } => {
                if let Some(decision) = agent.decision(&ask, &answer, by.as_ref()) {
                    self.decide(ask, decision);
                }
            }
            ChatRequest::Stop => match agent.stop(&self.chat) {
                Stop::Decisions(decisions) => {
                    for (ask, decision) in decisions {
                        self.decide(ask, decision);
                    }
                }
                Stop::Command(command) => self.commands.push(command),
                Stop::Nothing => {}
            },
            ChatRequest::Settings => {
                let command = agent.settings(&mut self.chat);
                self.commands.extend(command);
            }
            ChatRequest::Set { key, value } => {
                let command = agent.set(&mut self.chat, &key, &value);
                self.commands.extend(command);
            }
        }
    }

    fn decide(&mut self, ask: String, decision: Value) {
        let waits = self
            .agent
            .as_mut()
            .is_some_and(|agent| agent.answered(&mut self.chat, &ask, &decision));
        if !waits {
            return;
        }
        match self.waits.remove(&ask) {
            Some(wait) => {
                if let Err(Asked::Decision(decision)) = wait.send(Asked::Decision(decision)) {
                    self.keep(ask, decision);
                }
            }
            None => self.keep(ask, decision),
        }
    }

    fn keep(&mut self, ask: String, decision: Value) {
        if self.decisions.len() < MOST_DECISIONS {
            self.decisions.insert(ask, decision);
        }
    }

    fn attach(&mut self, person: ChatPerson, reply: oneshot::Sender<PipeEnds>) {
        self.publish();
        let (frames, receiver) = mpsc::channel(PIPE_QUEUE);
        let (sender, mut requests) = mpsc::channel::<Vec<u8>>(PIPE_QUEUE);
        let snapshot = encoded(&ChatFrame::Snapshot(Box::new(self.chat.snapshot())));
        if frames.try_send(snapshot).is_err() || reply.send(PipeEnds { sender, receiver }).is_err()
        {
            return;
        }
        self.made += 1;
        let viewer = self.made;
        let replies = frames.clone();
        self.viewers.insert(viewer, Viewer { person, frames });
        let jobs = self.own.clone();
        let (pictures, sent) = (self.pictures.clone(), self.files.clone());
        tokio::spawn(async move {
            let showing = Arc::new(Semaphore::new(MOST_PICTURES_AT_ONCE));
            while let Some(frame) = requests.recv().await {
                let Ok(Some((request, attached))) =
                    tokio::task::spawn_blocking(move || read_request(&frame)).await
                else {
                    continue;
                };
                if let ChatRequest::Picture {
                    name,
                    small,
                    offset,
                } = request
                {
                    let Ok(showing) = Arc::clone(&showing).acquire_owned().await else {
                        return;
                    };
                    let (folder, sent, replies) = (pictures.clone(), sent.clone(), replies.clone());
                    tokio::spawn(async move {
                        let frame = picture_frame(folder, sent, name, small, offset).await;
                        drop(replies.send(encoded(&frame)).await);
                        drop(showing);
                    });
                    continue;
                }
                let Some(jobs) = jobs.upgrade() else {
                    return;
                };
                if jobs
                    .send(Job::Request {
                        viewer,
                        request,
                        attached,
                    })
                    .await
                    .is_err()
                {
                    return;
                }
            }
            if let Some(jobs) = jobs.upgrade() {
                drop(jobs.send(Job::Detach { viewer }).await);
            }
        });
    }

    /// Broadcasts pending updates, dropping any slow viewer whose queue is full so it
    /// disconnects and resyncs via a fresh snapshot instead of blocking the room.
    fn publish(&mut self) {
        let Some(update) = self.chat.take() else {
            return;
        };
        if self.viewers.is_empty() {
            return;
        }
        let frame = encoded(&ChatFrame::Update(update));
        self.viewers
            .retain(|_, viewer| viewer.frames.try_send(frame.clone()).is_ok());
    }

    fn tell(&mut self) {
        if let Some(agent) = &mut self.agent {
            self.commands.extend(agent.commands(&mut self.chat));
        }
        if !self.commands.is_empty()
            && let Some(poll) = self.poll.take()
            && let Err(Some(commands)) = poll.send(Some(std::mem::take(&mut self.commands)))
        {
            self.commands = commands;
        }
        let linked = self
            .agent
            .as_ref()
            .filter(|agent| agent.is_linked())
            .map(|agent| ChatAgent {
                face: if self.opens == Some(agent.name()) {
                    TerminalFace::Chat
                } else {
                    agent.works_in()
                },
                helpers: self.chat.helpers(),
                runs: runs(agent.as_ref(), &self.chat),
            });
        self.linked.send_if_modified(|current| {
            let changed = *current != linked;
            *current = linked;
            changed
        });
        self.publish();
    }
}

fn runs(agent: &dyn Agent, chat: &Chat) -> Option<AgentRuns> {
    let (model, context) = agent.runs(chat.facts())?;
    let agent = crate::agents::Agent::named(agent.name())?;
    Some(AgentRuns {
        agent,
        settings: agent.running(model, context)?,
    })
}

fn encoded(frame: &ChatFrame) -> Vec<u8> {
    serde_json::to_vec(frame).unwrap_or_default()
}

/// The part of the picture `name` from `offset` that a viewer asked for, from the `folder` of the
/// chat's pictures or the folder of the files that people `sent` the session; a part of no bytes in
/// all when the chat no longer keeps it.
async fn picture_frame(
    folder: Option<PathBuf>,
    sent: Option<PathBuf>,
    name: String,
    small: bool,
    offset: u64,
) -> ChatFrame {
    let side = small.then_some(super::SMALL_PICTURE_SIDE);
    let asked = name.clone();
    let part = match folder {
        Some(folder) => tokio::task::spawn_blocking(move || {
            picture_part(&folder, sent.as_deref(), &asked, side, offset, PART_BYTES)
        })
        .await
        .ok()
        .and_then(|part| {
            part.inspect_err(|error| {
                if !matches!(error, crate::Error::NotFound) {
                    tracing::warn!(%error, "a picture of a chat was not shown");
                }
            })
            .ok()
        }),
        None => None,
    };
    let (bytes, total) = part.unwrap_or_default();
    ChatFrame::Picture {
        name,
        small,
        offset,
        total,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    }
}

/// The request of a frame without the bytes of its pictures and files, and these as a message
/// takes them or why it cannot have them, or `None` for a frame that is no request of a chat.
fn read_request(frame: &[u8]) -> Option<(ChatRequest, Result<Attached, Text>)> {
    let request = serde_json::from_slice::<ChatRequest>(frame).ok()?;
    let ChatRequest::Send {
        id,
        text,
        pictures,
        files,
    } = request
    else {
        return Some((request, Ok(Attached::default())));
    };
    if !super::is_message_id(&id) {
        tracing::warn!("a chat message came with an id that it does not take");
        return None;
    }
    let decode = |data: &str| {
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map(Bytes::from)
            .map_err(|_| text!("The file arrived damaged. Send it again."))
    };
    let attached = pictures
        .iter()
        .map(|data| decode(data))
        .collect::<Result<Vec<_>, _>>()
        .and_then(|pictures| {
            let files = files
                .into_iter()
                .map(|file| Ok((file.name, decode(&file.data)?)))
                .collect::<Result<Vec<_>, _>>()?;
            Attached::new(pictures, files).map_err(|error| error.text())
        });
    let request = ChatRequest::Send {
        id,
        text,
        pictures: Vec::new(),
        files: Vec::new(),
    };
    Some((request, attached))
}

/// Where the session's computer keeps the pictures and the files of a message, and the size of
/// each of its pictures by name.
struct Kept {
    pictures: Vec<String>,
    files: Vec<String>,
    sizes: Vec<(String, (u32, u32))>,
}

/// Keeps the pictures and the files of a message in `folder`, or `None` when one was not kept.
fn keep(folder: &std::path::Path, attached: Attached) -> Option<Kept> {
    let kept = |file: &crate::terminal::SentFile| match keep_file(folder, file)
        .map(|path| path.into_os_string().into_string())
    {
        Ok(Ok(path)) => Some(path),
        Ok(Err(_)) => {
            tracing::warn!("a file of a message has a path that is not UTF-8");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "a file of a message was not kept");
            None
        }
    };
    let sizes = attached
        .pictures
        .iter()
        .map(|picture| (picture.name(), picture.size()))
        .collect();
    let pictures = attached
        .pictures
        .into_iter()
        .map(|picture| kept(&picture.into_file()))
        .collect::<Option<_>>()?;
    let files = attached.files.iter().map(kept).collect::<Option<_>>()?;
    Some(Kept {
        pictures,
        files,
        sizes,
    })
}

/// Whether the agents of `peers` changed; a room without them never hears of a change.
async fn changed(peers: Option<&mut watch::Receiver<Peers>>) -> bool {
    match peers {
        Some(peers) => peers.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}
