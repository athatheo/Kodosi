use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

use base64::Engine as _;
use bytes::Bytes;
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::{JoinHandle, JoinSet},
    time::Instant,
};

use super::{
    ChatFrame, ChatPerson, ChatRequest, MOST_MESSAGE, MOST_QUEUED,
    agent::{self, Agent, Stop},
    mention::{Message, Peer, Peers},
    state::Chat,
};
use crate::{
    canvas::{PART_BYTES, PIPE_QUEUE, PipeEnds},
    terminal::{
        AgentRuns, Attached, ChatAgent, MOST_MESSAGE_FILES, SentFile, TerminalFace, keep_file,
        picture_part,
    },
    text::Text,
};

const JOBS: usize = 256;
const MOST_PICTURES_AT_ONCE: usize = 8;
const SILENCE: Duration = Duration::from_secs(45);
const TEXT_PACE: Duration = Duration::from_millis(66);
const GRACE: Duration = Duration::from_secs(3);
const INLINE_MESSAGE_BYTES: usize = 8 * 1024;
const INLINE_MESSAGE_LINES: usize = 120;
const PREVIEW_HEAD_BYTES: usize = 700;
const PREVIEW_HEAD_LINES: usize = 8;
const PREVIEW_TAIL_BYTES: usize = 350;
const PREVIEW_TAIL_LINES: usize = 4;
const MOST_DECISIONS: usize = 32;
const MOST_TAKEN: usize = 64;
const MOST_RETIRED_LINKS: usize = 16;

pub(super) enum Job {
    AwaitResume(tokio_util::sync::DropGuard),
    Attach {
        person: ChatPerson,
        reply: oneshot::Sender<PipeEnds>,
    },
    Request {
        viewer: u64,
        request: ChatRequest,
        attached: Result<Attached, Text>,
    },
    Detach {
        viewer: u64,
    },
    Events {
        link: String,
        batch: u64,
        events: Vec<Value>,
        process_session: Option<u32>,
        reply: oneshot::Sender<bool>,
    },
    #[cfg(unix)]
    Terminal {
        process_session: u32,
    },
    Opens {
        agent: Option<&'static str>,
    },
    Ask {
        link: String,
        ask: String,
        reply: oneshot::Sender<Asked>,
    },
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
    CanvasLink {
        reply: oneshot::Sender<Option<u64>>,
    },
    Prompt {
        agent: crate::agents::Agent,
        text: String,
        reply: oneshot::Sender<Result<(), Text>>,
    },
    CanvasFiles {
        generation: u64,
        files: Vec<(String, String)>,
    },
    AppShows {
        conversation: Option<String>,
        process_session: Option<u32>,
    },
    AppPlan {
        plan: Option<crate::agents::PlanReading>,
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
    plan: watch::Receiver<Option<crate::agents::PlanReading>>,
}

impl ChatHandle {
    pub(super) fn spawn(
        id: String,
        peers: Option<watch::Receiver<Peers>>,
        files: Option<PathBuf>,
        pictures: Option<PathBuf>,
    ) -> Self {
        let (jobs, receiver) = mpsc::channel(JOBS);
        let (linked, linking) = watch::channel(None);
        let (plan, planning) = watch::channel(None);
        let mut room = Room {
            id,
            peers,
            files,
            pictures,
            jobs: receiver,
            own: jobs.downgrade(),
            linked,
            plan,
            chat: Chat::at_home(
                kodosi_os::fs::home_dir()
                    .ok()
                    .and_then(|home| home.into_os_string().into_string().ok()),
            ),
            agent: None,
            link: None,
            retired: VecDeque::new(),
            generation: 0,
            process_session: None,
            opens: None,
            shown: None,
            heard: 0,
            seen: Instant::now(),
            told: Instant::now(),
            text_due: None,
            gone: None,
            poll: None,
            commands: Vec::new(),
            stop: None,
            waits: HashMap::new(),
            decisions: HashMap::new(),
            viewers: HashMap::new(),
            made: 0,
            taken: VecDeque::new(),
            resume: None,
        };
        room.know_peers();
        tokio::spawn(room.run());
        Self {
            jobs,
            linked: linking,
            plan: planning,
        }
    }

    pub(crate) fn await_resume(&self, guard: tokio_util::sync::DropGuard) -> crate::Result<()> {
        self.jobs
            .try_send(Job::AwaitResume(guard))
            .map_err(|_| crate::Error::Busy)
    }

    pub(super) fn jobs(&self) -> mpsc::WeakSender<Job> {
        self.jobs.downgrade()
    }

    pub(crate) fn linked(&self) -> watch::Receiver<Option<ChatAgent>> {
        self.linked.clone()
    }

    pub(crate) fn app_plan(&self) -> Option<crate::agents::PlanReading> {
        self.plan.borrow().clone()
    }

    pub(crate) fn forget_app_plan(&self) {
        drop(self.jobs.try_send(Job::AppPlan {
            plan: None,
            process_session: None,
        }));
    }

    pub(crate) async fn conversation(&self) -> Option<String> {
        let (reply, conversation) = oneshot::channel();
        self.jobs.send(Job::Conversation { reply }).await.ok()?;
        conversation.await.ok().flatten()
    }

    pub(crate) async fn canvas_link(&self) -> Option<u64> {
        let (reply, link) = oneshot::channel();
        self.jobs.send(Job::CanvasLink { reply }).await.ok()?;
        link.await.ok().flatten()
    }

    pub(crate) async fn canvas_files(&self, generation: u64, files: Vec<(String, String)>) {
        if !files.is_empty() {
            drop(self.jobs.send(Job::CanvasFiles { generation, files }).await);
        }
    }

    pub(crate) async fn app_conversation(&self) -> Option<String> {
        let (reply, conversation) = oneshot::channel();
        self.jobs.send(Job::AppConversation { reply }).await.ok()?;
        conversation.await.ok().flatten()
    }

    pub(crate) async fn prompt(
        &self,
        agent: crate::agents::Agent,
        text: String,
    ) -> crate::Result<()> {
        let (reply, sent) = oneshot::channel();
        self.jobs
            .try_send(Job::Prompt { agent, text, reply })
            .map_err(|_| crate::Error::Busy)?;
        sent.await
            .map_err(|_| crate::Error::Stopped)?
            .map_err(crate::Error::Text)
    }

    #[cfg(unix)]
    pub(crate) async fn runs_in(&self, process_session: u32) {
        self.jobs.send(Job::Terminal { process_session }).await.ok();
    }

    pub(crate) async fn opens_in(&self, agent: Option<&'static str>) {
        self.jobs.send(Job::Opens { agent }).await.ok();
    }

    pub(crate) async fn change(&self, line: String) -> bool {
        let (reply, taken) = oneshot::channel();
        if self.jobs.send(Job::Change { line, reply }).await.is_err() {
            return false;
        }
        taken.await.unwrap_or(false)
    }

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
    reader: JoinHandle<()>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

struct Room {
    id: String,
    peers: Option<watch::Receiver<Peers>>,
    files: Option<PathBuf>,
    pictures: Option<PathBuf>,
    jobs: mpsc::Receiver<Job>,
    own: mpsc::WeakSender<Job>,
    linked: watch::Sender<Option<ChatAgent>>,
    plan: watch::Sender<Option<crate::agents::PlanReading>>,
    chat: Chat,
    agent: Option<Box<dyn Agent>>,
    link: Option<String>,
    retired: VecDeque<String>,
    generation: u64,
    process_session: Option<u32>,
    opens: Option<&'static str>,
    shown: Option<String>,
    heard: u64,
    seen: Instant,
    gone: Option<Instant>,
    told: Instant,
    text_due: Option<Instant>,
    poll: Option<oneshot::Sender<Option<Vec<Value>>>>,
    commands: Vec<Value>,
    stop: Option<u64>,
    waits: HashMap<String, oneshot::Sender<Asked>>,
    decisions: HashMap<String, Value>,
    viewers: HashMap<u64, Viewer>,
    made: u64,
    taken: VecDeque<String>,
    resume: Option<tokio_util::sync::DropGuard>,
}

impl Room {
    async fn run(mut self) {
        loop {
            let check = self.check_at();
            let text_due = self.text_due;
            let reset = self
                .chat
                .facts()
                .limits
                .iter()
                .filter_map(|limit| limit.resets_at_ms)
                .min()
                .and_then(|ms| {
                    let left = ms.saturating_sub(crate::identity::now_ms());
                    Instant::now().checked_add(Duration::from_millis(left))
                });
            tokio::select! {
                job = self.jobs.recv() => match job {
                    Some(job) => self.handle(job).await,
                    None => return,
                },
                () = at(check) => self.lose(),
                () = at(reset) => {
                    let now = crate::identity::now_ms();
                    self.chat.change_facts(|facts| facts.limits.retain(|limit| limit.active_at(now)));
                }
                () = at(text_due) => self.text_due = None,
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
            Job::AwaitResume(guard) => self.resume = Some(guard),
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
                let in_terminal = self.from_own_terminal(process_session);
                if let Some(greeting) = greeting
                    && in_terminal
                    && self.link.as_deref() != Some(&link)
                    && !self.retired.contains(&link)
                {
                    self.follow(link.clone(), greeting);
                }
                let ours = in_terminal && self.hears(&link);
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
                    self.retire_link();
                } else if self.chat.has_reset() {
                    self.generation += 1;
                    self.retire_commands();
                }
            }
            Job::Ask { link, ask, reply } => {
                if !self.hears(&link) {
                    drop(reply.send(Asked::Closed));
                } else if self.chat.asks().iter().any(|open| open.id == ask) {
                    // A newly opened request supersedes an uncollected answer
                    // with the same native ID.
                    self.decisions.remove(&ask);
                    self.waits.insert(ask, reply);
                } else if let Some(decision) = self.decisions.remove(&ask) {
                    drop(reply.send(Asked::Decision(decision)));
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
            Job::CanvasLink { reply } => {
                let _ = reply.send(self.is_linked().then_some(self.generation));
            }
            Job::Prompt { agent, text, reply } => {
                let result = self
                    .message(None, &text, Attached::default(), Some(agent.name()))
                    .await;
                drop(reply.send(result));
            }
            Job::CanvasFiles { generation, files } => {
                // A slow show must not cross a conversation reset or provider replacement.
                if self.generation == generation && self.is_linked() {
                    for (key, name) in files {
                        if !self.chat.items().iter().any(|item| matches!(
                            &item.body, super::ChatBody::CanvasFile { key: shown, .. } if shown == &key
                        )) {
                            self.chat.push(crate::identity::now_ms(), super::ChatBody::CanvasFile { key, name });
                        }
                    }
                }
            }
            Job::AppConversation { reply } => drop(reply.send(self.shown.clone())),
            Job::AppShows {
                conversation,
                process_session,
            } => {
                if self.from_own_terminal(process_session) {
                    self.shown = conversation;
                }
            }
            Job::AppPlan {
                plan,
                process_session,
            } => {
                if self.from_own_terminal(process_session) {
                    self.plan.send_replace(plan);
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
        let replacement = if self
            .agent
            .as_ref()
            .is_some_and(|agent| agent.name() == name)
        {
            None
        } else {
            let Some(agent) = agent::named(name) else {
                return;
            };
            Some(agent)
        };
        if self.link.is_some() {
            self.lose();
            self.retire_link();
        }
        if let Some(agent) = replacement {
            self.chat.return_pending();
            self.chat.reset();
            self.chat.set_commands([]);
            self.chat.set_settings([]);
            self.agent = Some(agent);
        } else if let Some(agent) = &mut self.agent {
            agent.relinked(&mut self.chat);
        }
        self.link = Some(link);
        self.generation += 1;
        self.heard = 0;
    }

    fn retire_link(&mut self) {
        // Extensions repeat a whole batch, including hello, on a lost reply.
        if let Some(link) = self.link.take() {
            if self.retired.len() == MOST_RETIRED_LINKS {
                self.retired.pop_front();
            }
            self.retired.push_back(link);
        }
        if let Some(poll) = self.poll.take() {
            drop(poll.send(None));
        }
        self.retire_commands();
    }

    fn retire_commands(&mut self) {
        self.stop = None;
        self.commands.clear();
        self.decisions.clear();
        for (_, wait) in self.waits.drain() {
            drop(wait.send(Asked::Closed));
        }
    }

    fn is_linked(&self) -> bool {
        self.agent.as_ref().is_some_and(|agent| agent.is_linked())
    }

    fn from_own_terminal(&self, process_session: Option<u32>) -> bool {
        self.process_session
            .zip(process_session)
            .is_none_or(|(own, sender)| own == sender)
    }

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
        let Some(source) = self.viewers.get(&viewer) else {
            return;
        };
        if let ChatRequest::Send {
            destination,
            id,
            text,
            prompt_for,
            ..
        } = request
        {
            let Ok(reply) = source.frames.clone().try_reserve_owned() else {
                self.viewers.remove(&viewer);
                return;
            };
            let taken = match attached {
                // A retry of an accepted message only needs its receipt.
                _ if self.taken.contains(&id) => Ok(()),
                _ if destination != self.chat.destination() => {
                    Err(text!("This message was not sent to the new conversation."))
                }
                Ok(attached) => {
                    self.message(
                        Some(source.person.clone()),
                        &text,
                        attached,
                        prompt_for.map(crate::agents::Agent::name),
                    )
                    .await
                }
                Err(refusal) => Err(refusal),
            };
            if taken.is_ok() && !self.taken.contains(&id) {
                if self.taken.len() == MOST_TAKEN {
                    self.taken.pop_front();
                }
                self.taken.push_back(id.clone());
            }
            drop(reply.send(encoded(&ChatFrame::Sent {
                id,
                refusal: taken.err(),
            })));
            return;
        }
        match &request {
            ChatRequest::HandOff { destination, .. }
            | ChatRequest::Stop { destination, .. }
            | ChatRequest::Settings { destination }
            | ChatRequest::Set { destination, .. }
                if destination != self.chat.destination() =>
            {
                return;
            }
            _ => {
                if matches!(
                    request,
                    ChatRequest::Answer { .. }
                        | ChatRequest::Stop { .. }
                        | ChatRequest::HandOff { .. }
                ) {
                    self.resume = None;
                }
                self.act(viewer, request);
            }
        }
    }

    async fn message(
        &mut self,
        by: Option<ChatPerson>,
        text: &str,
        attached: Attached,
        prompt_for: Option<&str>,
    ) -> Result<(), Text> {
        let full = || {
            text!(
                "There are {most} messages waiting. Remove one or wait for the agent to read one.",
                most = MOST_QUEUED,
            )
        };
        if !self.is_linked()
            || prompt_for
                .is_some_and(|name| self.agent.as_ref().is_none_or(|agent| agent.name() != name))
        {
            return Err(text!(
                "The agent takes no messages now. Send it again once it is back."
            ));
        }
        if self.chat.is_full() {
            return Err(full());
        }
        if prompt_for.is_some() {
            if text.trim().is_empty() || text.len() > MOST_MESSAGE {
                return Err(text!("The text is empty or too long."));
            }
            self.chat.queue_prompt(text, by).ok_or_else(full)?;
            if let Some(agent) = &mut self.agent {
                agent.retry();
            }
            return Ok(());
        }
        let (pictured, mut files) = if attached.pictures.is_empty() && attached.files.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let missing =
                || text!("Kodosi could not keep the files of this message. Send it again.");
            let folder = self.files.clone().ok_or_else(missing)?;
            let kept = tokio::task::spawn_blocking(move || keep(&folder, attached))
                .await
                .ok()
                .flatten()
                .ok_or_else(missing)?;
            for (name, size) in kept.sizes {
                self.chat.know_size(name, size);
            }
            (kept.pictures, kept.files)
        };
        let text = text.trim();
        if text.is_empty() && pictured.is_empty() && files.is_empty() {
            return Ok(());
        }
        let inline_text = message_text(text, self.files.as_deref(), &mut files).await?;
        let peers = self.peers();
        let message = Message::naming(inline_text, &peers).with_files(&files);
        let id = self.chat.queue(message, by, pictured).ok_or_else(full)?;
        self.resume = None;
        if let Some(agent) = &mut self.agent {
            if !agent.takes(text) {
                self.chat.in_terminal(&id);
            }
            agent.retry();
        }
        Ok(())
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
            ChatRequest::HandOff { terminal, .. } => {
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
                if let Some(native) = self.chat.provider_ask(&ask, &answer).map(str::to_owned) {
                    if let Some(decision) =
                        agent.decision(&mut self.chat, &native, &answer, by.as_ref())
                    {
                        self.decide(native, decision);
                    } else if let Some(source) = self.viewers.get(&viewer)
                        && source
                            .frames
                            .try_send(encoded(&ChatFrame::AnswerRejected(ask)))
                            .is_err()
                    {
                        // A reconnect also reconciles the sender's pending replies.
                        self.viewers.remove(&viewer);
                    }
                }
            }
            ChatRequest::Stop { revision, .. } => {
                if self.chat.can_stop(revision) {
                    self.stop = Some(revision);
                }
            }
            ChatRequest::Settings { .. } => {
                let command = agent.settings(&mut self.chat);
                self.commands.extend(command);
            }
            ChatRequest::Set { key, value, .. } => {
                let command = agent.set(&mut self.chat, &key, &value);
                self.commands.extend(command);
            }
        }
    }

    fn stop_if_current(&mut self) {
        let Some(revision) = self.stop else { return };
        if !self.chat.can_stop(revision) {
            self.stop = None;
            return;
        }
        // Questions have their own waiting channel. For an ordinary interrupt,
        // wait until the provider can collect it before marking the turn stopped.
        if self.chat.asks().is_empty() && self.poll.as_ref().is_none_or(|poll| poll.is_closed()) {
            return;
        }
        self.stop = None;
        let Some(agent) = &mut self.agent else { return };
        match agent.stop(&mut self.chat) {
            Stop::Decisions(decisions) => {
                for (ask, decision) in decisions {
                    self.decide(ask, decision);
                }
            }
            Stop::Command(command) => self.commands.push(command),
            Stop::Nothing => {}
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
        let jobs = self.own.clone();
        let (pictures, sent) = (self.pictures.clone(), self.files.clone());
        let reader = tokio::spawn(async move {
            let mut showing = JoinSet::new();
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
                    if showing.len() == MOST_PICTURES_AT_ONCE {
                        drop(showing.join_next().await);
                    }
                    let (folder, sent, replies) = (pictures.clone(), sent.clone(), replies.clone());
                    showing.spawn(async move {
                        let frame = picture_frame(folder, sent, name, small, offset).await;
                        drop(replies.send(encoded(&frame)).await);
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
        self.viewers.insert(
            viewer,
            Viewer {
                person,
                frames,
                reader,
            },
        );
    }

    fn publish_text_in_pace(&mut self) {
        let next = self.told + TEXT_PACE;
        if self.chat.only_grew() && !self.viewers.is_empty() && Instant::now() < next {
            self.text_due = Some(next);
        } else {
            self.publish();
        }
    }

    fn publish(&mut self) {
        self.text_due = None;
        let Some(update) = self.chat.take() else {
            return;
        };
        self.told = Instant::now();
        if self.viewers.is_empty() {
            return;
        }
        let frame = encoded(&ChatFrame::Update(update));
        self.viewers
            .retain(|_, viewer| viewer.frames.try_send(frame.clone()).is_ok());
    }

    fn tell(&mut self) {
        self.stop_if_current();
        // Asking an adapter for commands hands it the queued message. Keep
        // the message removable until there is a provider ready to take it.
        if self.poll.as_ref().is_some_and(|poll| !poll.is_closed())
            && let Some(agent) = &mut self.agent
        {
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
                helpers: self.chat.activity().helper_count(),
                runs: runs(agent.as_ref(), &self.chat),
                plan: agent.plan(),
            });
        self.linked.send_if_modified(|current| {
            let changed = *current != linked;
            *current = linked;
            changed
        });
        self.publish_text_in_pace();
    }
}

async fn at(time: Option<Instant>) {
    match time {
        Some(time) => tokio::time::sleep_until(time).await,
        None => std::future::pending().await,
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

fn read_request(frame: &[u8]) -> Option<(ChatRequest, Result<Attached, Text>)> {
    let request = serde_json::from_slice::<ChatRequest>(frame).ok()?;
    let ChatRequest::Send {
        destination,
        id,
        text,
        prompt_for,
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
        destination,
        id,
        text,
        prompt_for,
        pictures: Vec::new(),
        files: Vec::new(),
    };
    Some((request, attached))
}

struct Kept {
    pictures: Vec<String>,
    files: Vec<String>,
    sizes: Vec<(String, (u32, u32))>,
}

fn keep_path(folder: &Path, file: &SentFile) -> Option<String> {
    match keep_file(folder, file).map(|path| path.into_os_string().into_string()) {
        Ok(Ok(path)) => Some(path),
        Ok(Err(_)) => {
            tracing::warn!("a file of a message has a path that is not UTF-8");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "a file of a message was not kept");
            None
        }
    }
}

fn keep(folder: &Path, attached: Attached) -> Option<Kept> {
    let sizes = attached
        .pictures
        .iter()
        .map(|picture| (picture.name(), picture.size()))
        .collect();
    let pictures = attached
        .pictures
        .into_iter()
        .map(|picture| keep_path(folder, &picture.into_file()))
        .collect::<Option<_>>()?;
    let files = attached
        .files
        .iter()
        .map(|file| keep_path(folder, file))
        .collect::<Option<_>>()?;
    Some(Kept {
        pictures,
        files,
        sizes,
    })
}

fn is_long_message(text: &str) -> bool {
    text.len() > INLINE_MESSAGE_BYTES
        || text.bytes().filter(|&b| b == b'\n').count() >= INLINE_MESSAGE_LINES
}

async fn message_text(
    text: &str,
    folder: Option<&Path>,
    files: &mut Vec<String>,
) -> Result<String, Text> {
    if let Some(folder) = folder
        && files.len() < MOST_MESSAGE_FILES
        && !agent::is_command(text)
        && is_long_message(text)
    {
        let folder = folder.to_owned();
        let full = Bytes::copy_from_slice(text.as_bytes());
        let saved = tokio::task::spawn_blocking(move || {
            let file = SentFile::new(full, "message.txt".to_owned()).ok()?;
            keep_path(&folder, &file)
        })
        .await;
        if let Ok(Some(path)) = saved {
            files.push(path);
            return Ok(long_message_preview(text));
        }
        if text.len() > MOST_MESSAGE {
            return Err(text!(
                "Kodosi could not keep the files of this message. Send it again."
            ));
        }
    }
    if text.len() > MOST_MESSAGE {
        return Err(text!("The text is empty or too long."));
    }
    Ok(text.to_owned())
}

fn long_message_preview(text: &str) -> String {
    let head_end = {
        let mut end = 0;
        let mut lines = 0;
        for (idx, ch) in text.char_indices() {
            let next = idx + ch.len_utf8();
            if next > PREVIEW_HEAD_BYTES {
                break;
            }
            end = next;
            if ch == '\n' {
                lines += 1;
                if lines >= PREVIEW_HEAD_LINES {
                    break;
                }
            }
        }
        end
    };
    let tail_start = {
        let mut start = text.len();
        let mut lines = 0;
        for (idx, ch) in text.char_indices().rev() {
            if idx < head_end || text.len() - idx > PREVIEW_TAIL_BYTES {
                break;
            }
            if ch == '\n' {
                lines += 1;
                if lines > PREVIEW_TAIL_LINES {
                    break;
                }
            }
            start = idx;
        }
        start
    };
    let head = text[..head_end].trim_end();
    let tail = text[tail_start..].trim_start();
    if tail.is_empty() || tail_start <= head_end {
        format!("{head}\n…")
    } else {
        format!("{head}\n…\n{tail}")
    }
}

async fn changed(peers: Option<&mut watch::Receiver<Peers>>) -> bool {
    match peers {
        Some(peers) => peers.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod long_message_tests {
    use super::*;

    #[tokio::test]
    async fn long_message_saves_full_text_and_keeps_head_and_tail_preview() {
        let dir = tempfile::tempdir().unwrap();
        let files_dir = std::fs::canonicalize(dir.path()).unwrap().join("files");
        for line in ["frame line 0x104e0c000\n", "字\n", "🌍", "α", "x"] {
            let head = "crash report header\n";
            let tail = "\nclosing note with bug 18";
            let repeats = if line.ends_with('\n') {
                INLINE_MESSAGE_LINES
            } else {
                INLINE_MESSAGE_BYTES / line.len()
            };
            let body = format!("{head}{}{tail}", line.repeat(repeats));
            let mut files = Vec::new();
            let preview = message_text(&body, Some(&files_dir), &mut files)
                .await
                .unwrap();
            let path = files.pop().expect("saved txt file");
            assert!(path.ends_with(".txt"));
            assert_eq!(std::fs::read_to_string(path).unwrap(), body);

            let (start, end) = preview.split_once("\n…\n").unwrap();
            assert!(start.starts_with(head) && body.starts_with(start));
            assert!(end.ends_with(tail) && body.ends_with(end));
            assert!(preview.len() < 1400);
        }
    }

    #[tokio::test]
    async fn a_message_without_its_text_file_goes_whole_or_is_refused() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let folder = Some(file.path());
        let mut files = Vec::new();
        let fits = "a".repeat(MOST_MESSAGE);
        assert_eq!(message_text(&fits, folder, &mut files).await.unwrap(), fits);
        let too_long = format!("{fits}b");
        assert!(message_text(&too_long, folder, &mut files).await.is_err());
        assert!(files.is_empty());

        let dir = tempfile::tempdir().unwrap();
        let mut full = vec!["note.txt".to_owned(); MOST_MESSAGE_FILES];
        assert!(
            message_text(&too_long, Some(dir.path()), &mut full)
                .await
                .is_err()
        );
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    }
}
