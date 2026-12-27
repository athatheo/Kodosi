//! Messages from projects to the agent of a session: checked, waiting, and typed when it can read
//! them.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use uuid::Uuid;

use super::{
    Runtime,
    local::{Access, Local},
    target::{Target, type_line},
};
use crate::{
    Command, Error, Result,
    chat::relay::{self, Mention},
    projects::{Message, Snapshot},
    terminal::{ProgramState, ProgramStatus},
};

const MOST_WAITING: usize = 20;
const MOST_UNCHECKED: usize = 64;
pub(super) const CHECK_PATIENCE: std::time::Duration = std::time::Duration::from_mins(10);
const SPACING: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Unchecked {
    pub terminal: Uuid,
    pub mention: Mention,
    pub since: tokio::time::Instant,
}

pub(super) type Author = (Uuid, String);
pub(super) type Answers = HashMap<Author, Option<bool>>;

/// The project messages that name a session here, from the moment they arrive until its agent
/// has them: first the author is checked, then they wait for the agent, then they are typed.
#[derive(Default)]
pub(super) struct Mentions {
    seen: HashMap<Uuid, u64>,
    waiting: HashMap<Uuid, Vec<Mention>>,
    told: HashMap<Uuid, tokio::time::Instant>,
    telling: HashMap<Uuid, Vec<Mention>>,
    checking: HashMap<Uuid, Vec<Unchecked>>,
    unchecked: Vec<Unchecked>,
}

impl Mentions {
    /// Apply removals to both waiting messages and author checks already in flight.
    /// Preserve the latest position when clearing or reordering a page.
    pub(super) fn observe<'a>(&mut self, project: Uuid, content: &'a Snapshot) -> Vec<&'a Message> {
        let cleared = content.cleared_position;
        let deleted: HashSet<_> = content
            .messages
            .iter()
            .chain(&content.replacements)
            .filter(|message| message.deleted)
            .map(|message| message.position)
            .collect();
        if cleared > 0 || !deleted.is_empty() {
            self.retain(|_, mention| {
                mention.project_id != project
                    || (mention.position > cleared && !deleted.contains(&mention.position))
            });
        }
        let previous = self.seen.get(&project).copied();
        let mut latest = previous.unwrap_or_default().max(cleared);
        let mut fresh = Vec::new();
        for message in &content.messages {
            let position = message.position;
            latest = latest.max(position);
            if previous.is_some_and(|seen| position > seen)
                && position > cleared
                && !deleted.contains(&position)
                && message.text.contains('@')
            {
                fresh.push(message);
            }
        }
        self.seen.insert(project, latest);
        fresh
    }

    fn keep(&mut self, terminal: Uuid, mention: Mention) {
        let waiting = self.waiting.entry(terminal).or_default();
        if waiting
            .iter()
            .any(|kept| kept.position == mention.position && kept.project_id == mention.project_id)
        {
            return;
        }
        waiting.push(mention);
        let extra = waiting.len().saturating_sub(MOST_WAITING);
        waiting.drain(..extra);
    }

    fn retain(&mut self, mut keep: impl FnMut(Uuid, &Mention) -> bool) {
        for (&id, mentions) in self.waiting.iter_mut().chain(&mut self.telling) {
            mentions.retain(|mention| keep(id, mention));
        }
        self.waiting.retain(|_, waiting| !waiting.is_empty());
        for checks in self.checking.values_mut().chain([&mut self.unchecked]) {
            checks.retain(|check| keep(check.terminal, &check.mention));
        }
    }

    pub(super) fn wait_for_check(&mut self, unchecked: Unchecked) {
        self.unchecked.push(unchecked);
        let extra = self.unchecked.len().saturating_sub(MOST_UNCHECKED);
        self.unchecked.drain(..extra);
    }

    /// Whether a message waits for the check of its author.
    fn awaits_check(&self) -> bool {
        !self.unchecked.is_empty()
    }

    pub(super) fn start_check(
        &mut self,
        now: tokio::time::Instant,
    ) -> Option<(Uuid, BTreeSet<Author>)> {
        let mut checks = std::mem::take(&mut self.unchecked);
        checks.retain(|waiting| now.duration_since(waiting.since) < CHECK_PATIENCE);
        if checks.is_empty() {
            return None;
        }
        let authors = checks
            .iter()
            .map(|check| (check.mention.project_id, check.mention.author.clone()))
            .collect();
        let id = Uuid::now_v7();
        self.checking.insert(id, checks);
        Some((id, authors))
    }

    pub(super) fn checked(&mut self, id: Uuid, answers: &Answers) {
        let Some(checks) = self.checking.remove(&id) else {
            return;
        };
        for check in checks {
            match answers.get(&(check.mention.project_id, check.mention.author.clone())) {
                Some(Some(true)) => self.keep(check.terminal, check.mention),
                Some(Some(false)) => {}
                Some(None) | None => self.wait_for_check(check),
            }
        }
    }

    pub(super) fn retain_projects(&mut self, present: &BTreeSet<String>) {
        self.seen.retain(|id, _| present.contains(&id.to_string()));
        self.retain(|_, mention| present.contains(&mention.project_id.to_string()));
    }

    /// The sessions that hear their messages next: nothing is on its way to them, and the last
    /// ones are a while ago.
    fn due(&self, now: tokio::time::Instant) -> impl Iterator<Item = Uuid> {
        self.waiting.keys().copied().filter(move |id| {
            !self.telling.contains_key(id)
                && self
                    .told
                    .get(id)
                    .is_none_or(|at| now.duration_since(*at) >= SPACING)
        })
    }

    /// Takes what waits for a session, to type it.
    fn take(&mut self, terminal: Uuid) -> Option<Vec<Mention>> {
        self.waiting.remove(&terminal)
    }

    /// These messages are typed into the session now.
    fn typing(&mut self, terminal: Uuid, mentions: Vec<Mention>) {
        self.telling.insert(terminal, mentions);
    }

    /// The typing is over. Gives what was typed.
    fn typed(&mut self, terminal: Uuid) -> Option<Vec<Mention>> {
        self.telling.remove(&terminal)
    }

    /// The session has its messages, so the next ones wait a while.
    fn heard(&mut self, terminal: Uuid, now: tokio::time::Instant) {
        self.told.insert(terminal, now);
    }

    /// The session did not get these, so they wait for it again.
    fn keep_all(&mut self, terminal: Uuid, mentions: Vec<Mention>) {
        for mention in mentions {
            self.keep(terminal, mention);
        }
    }

    pub(super) fn forget(&mut self, terminal: Uuid) {
        self.retain(|id, _| id != terminal);
        self.told.remove(&terminal);
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What the tests look at.
#[cfg(test)]
impl Mentions {
    pub(super) fn waiting(&self, terminal: Uuid) -> &[Mention] {
        self.waiting.get(&terminal).map_or(&[], Vec::as_slice)
    }

    pub(super) fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub(super) fn unchecked(&mut self) -> &mut Vec<Unchecked> {
        &mut self.unchecked
    }

    pub(super) fn running_check(&self) -> Option<Uuid> {
        self.checking.keys().next().copied()
    }
}

pub(super) fn takes_messages(program: Option<&str>, status: Option<&ProgramStatus>) -> bool {
    program.is_some_and(crate::agents::is_agent_name)
        && status.is_some_and(|status| status.state != ProgramState::Blocked)
}

fn can_mention(access: &Access, owner: Option<&str>, author: &str) -> bool {
    Some(author) == owner || access.has(author)
}

impl Runtime {
    // Drop queued messages and pending author checks at the point access changes.
    // Rejoining later must not revive them.
    pub(super) fn prune_mentions(&mut self) {
        let owner = self.scope.user.as_deref();
        self.here.mentions.retain(|terminal, mention| {
            self.here
                .local
                .get(&terminal)
                .is_some_and(|local| can_mention(&local.access, owner, &mention.author))
        });
    }

    pub(in crate::runtime) fn note_mentions(&mut self, content: &Snapshot) {
        let id = content.project_id.as_str();
        let Ok(project) = Uuid::parse_str(id) else {
            return;
        };
        let fresh = self.here.mentions.observe(project, content);
        if fresh.is_empty() {
            return;
        }
        let terminals = self
            .here
            .local
            .iter()
            .filter(|(_, local)| local.access.project.as_deref() == Some(id))
            .map(|(terminal, local)| (Some(*terminal), local.name.as_str()))
            .chain(
                self.remotes
                    .all()
                    .map(|remote| &remote.listed)
                    .filter(|listed| listed.project_id == Some(project))
                    .map(|listed| (None, listed.name.as_str())),
            )
            .collect::<Vec<_>>();
        let names = crate::names::MentionNames::new(terminals.iter().map(|(_, name)| *name));
        let name = self.lists.project_name(id);
        let name = name.unwrap_or_else(|| "project".to_owned());
        let now = tokio::time::Instant::now();
        for message in fresh {
            let targets = names
                .find(&message.text)
                .into_iter()
                .filter_map(|(_, index)| terminals[index].0)
                .collect::<HashSet<_>>();
            if targets.is_empty() {
                continue;
            }
            let from = message.terminal_id.as_deref();
            let from = from.and_then(|terminal| Uuid::parse_str(terminal).ok());
            let person = message.author_name.clone();
            let sender = match message.agent.clone() {
                Some(agent) => relay::Sender::Agent {
                    person,
                    agent,
                    terminal: from.and_then(|terminal| self.place(terminal)),
                },
                None => relay::Sender::Person(person),
            };
            let author = message.author_id.as_str();
            for terminal in targets {
                let access = &self.here.local[&terminal].access;
                let owner = self.scope.user.as_deref();
                if Some(terminal) == from || !can_mention(access, owner, author) {
                    continue;
                }
                let mention = Mention {
                    author: author.to_owned(),
                    project: name.clone(),
                    project_id: project,
                    from: sender.clone(),
                    text: message.text.clone(),
                    position: message.position,
                };
                if Some(author) == owner {
                    self.here.mentions.keep(terminal, mention);
                } else {
                    self.here.mentions.wait_for_check(Unchecked {
                        terminal,
                        mention,
                        since: now,
                    });
                }
            }
        }
        self.check_mentions();
        self.tell_mentions();
    }

    pub(super) fn check_mentions(&mut self) {
        if !self.here.mentions.awaits_check() || self.job_capacity().is_err() {
            return;
        }
        let Some((id, authors)) = self.here.mentions.start_check(tokio::time::Instant::now())
        else {
            return;
        };
        let network = self.network.clone();
        let checking = async move {
            let mut answers = HashMap::new();
            if let Ok(credentials) = network.credentials() {
                for (project, author) in authors {
                    let answer = match network
                        .project_identity(&credentials, project, &author)
                        .await
                    {
                        Ok(_) => Some(true),
                        Err(error) if error.unanswered() => None,
                        Err(_) => Some(false),
                    };
                    answers.insert((project, author), answer);
                }
            }
            answers
        };
        self.spawn_for_person(checking, move |runtime, answers| {
            runtime.here.mentions.checked(id, &answers);
            runtime.tell_mentions();
        });
    }

    fn place(&self, id: Uuid) -> Option<relay::Place> {
        let entry = self.entry(id)?;
        Some(relay::Place {
            id,
            name: entry.name,
            folder: entry.working_dir,
        })
    }

    pub(super) fn send_message(
        &mut self,
        command: &Command,
        text: &str,
        from: Option<&str>,
        agent: Option<&str>,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let from = from.map(crate::ids::parse_id).transpose()?;
        if from == Some(id) {
            return Err(Error::Invalid(
                "This is your own session. Send the message to another session.".to_owned(),
            ));
        }
        let line = crate::chat::relay::message_line(&self.sender(from, agent), text);
        let delivery = type_line(&self.target(id)?, line, true);
        self.terminal_job(command, delivery);
        Ok(())
    }

    pub(super) fn sender(&self, from: Option<Uuid>, agent: Option<&str>) -> relay::Sender {
        let person = self
            .person_name()
            .unwrap_or_else(|| relay::LOCAL_PERSON.to_owned());
        let agent = agent.map(str::to_owned).or_else(|| {
            let agent = self.here.local.get(&from?)?.agent()?;
            Some(agent.label().to_owned())
        });
        match agent {
            Some(agent) => relay::Sender::Agent {
                person,
                agent,
                terminal: from.and_then(|id| self.place(id)),
            },
            None => relay::Sender::Person(person),
        }
    }

    pub(super) fn tell_mentions(&mut self) {
        let due = self.here.mentions.due(tokio::time::Instant::now());
        let ready = due
            .filter(|id| self.here.local.get(id).is_some_and(Local::takes_messages))
            .collect::<Vec<_>>();
        for id in ready {
            let Some(mut waiting) = self.here.mentions.take(id) else {
                continue;
            };
            let local = &self.here.local[&id];
            let project = local.access.project_id();
            waiting.retain(|mention| {
                Some(mention.project_id) == project
                    && can_mention(&local.access, self.scope.user.as_deref(), &mention.author)
            });
            let Some(line) = relay::mention_line(&waiting) else {
                continue;
            };
            let terminal: Target = Arc::new(local.terminal.clone());
            let delivery = type_line(&terminal, line, true);
            self.here.mentions.typing(id, waiting);
            self.spawn_for_person(delivery, move |runtime, result| runtime.told(id, result));
        }
    }

    fn told(&mut self, id: Uuid, result: Result<()>) {
        let Some(told) = self.here.mentions.typed(id) else {
            return;
        };
        if told.is_empty() || !self.here.local.contains_key(&id) {
            return;
        }
        match result {
            Ok(())
            | Err(
                Error::EnterHeld
                | Error::Input {
                    unconfirmed: true, ..
                },
            ) => self.here.mentions.heard(id, tokio::time::Instant::now()),
            Err(error) => {
                tracing::debug!(%id, %error, "a project message waits for the agent");
                self.here.mentions.keep_all(id, told);
            }
        }
    }
}
