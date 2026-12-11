use std::sync::Arc;

use super::{ChatFile, ChatMention, ChatPeer, ChatPicture, ChatRelay};
use crate::agents::Agent;

const NAMED: &str = "[Kodosi] @";
const DETAILS: &str = " in a Kodosi session. Details: kodosi session info \"";
const HANDED: &str = "[Kodosi] Hand-off: continue the work of @";
const READ_IT: &str = " in a Kodosi session. Read its conversation: kodosi session read \"";
const READ_END: &str = "\" --conversation";
const PICTURE: &str = "[Kodosi] The person sent a picture. Read this file to see it: ";
const FILE: &str = "[Kodosi] The person sent a file: ";
const RELAY_PREFIX: &str = "[Kodosi] Message from ";
const RELAY_BATCH_PREFIX: &str = "[Kodosi] ";
const RELAY_BATCH_MID: &str = " messages in the project \"";
const RELAY_BATCH_FROM: &str = "\" name your session, from ";
const RELAY_BATCH_READ: &str = ". Read them with kodosi project read --since ";
const RELAY_PROJECT_IN: &str = " in the project \"";
const RELAY_PROJECT_REPLY: &str = " If you answer: kodosi project post \"text\".";
const RELAY_SESSION_REPLY_START: &str = " If you answer: kodosi session message \"";
const RELAY_SESSION_REPLY_END: &str = "\" \"text\".";
const RELAY_JUDGMENT_ONE: &str =
    " Use your own judgment and your current work to decide if and how to act on it.";
const RELAY_JUDGMENT_MANY: &str =
    " Use your own judgment and your current work to decide if and how to act on them.";

pub(crate) type Peers = Arc<Vec<Peer>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Peer {
    pub(crate) shown: ChatPeer,
    pub(crate) name: String,
    pub(crate) agent: Agent,
}

impl Peer {
    fn mention(&self) -> ChatMention {
        ChatMention {
            name: self.name.clone(),
            agent: self.agent.name().to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Message {
    pub(super) words: String,
    pub(super) relay: Option<ChatRelay>,
    pub(super) mentions: Vec<ChatMention>,
    pub(super) handoff: Option<ChatMention>,
    pub(super) pictures: Vec<ChatPicture>,
    pub(super) files: Vec<ChatFile>,
    pub(super) said: String,
}

impl From<String> for Message {
    fn from(words: String) -> Self {
        Self {
            said: words.clone(),
            words,
            relay: None,
            mentions: Vec::new(),
            handoff: None,
            pictures: Vec::new(),
            files: Vec::new(),
        }
    }
}

impl Message {
    pub(super) fn naming(words: String, peers: &[Peer]) -> Self {
        let named = named(&words, peers);
        if named.is_empty() || super::agent::is_command(&words) {
            return words.into();
        }
        let lines = named
            .iter()
            .map(|peer| {
                format!(
                    "{NAMED}{name} is {agent}{DETAILS}{name}\"",
                    name = peer.name,
                    agent = peer.agent.label()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            said: format!("{words}\n\n{lines}"),
            relay: None,
            mentions: named.iter().map(|peer| peer.mention()).collect(),
            words,
            handoff: None,
            pictures: Vec::new(),
            files: Vec::new(),
        }
    }

    pub(super) fn with_files(self, paths: &[String]) -> Self {
        if super::agent::is_command(&self.words) {
            return self;
        }
        Self {
            said: with_lines(&self.said, FILE, paths),
            files: paths.iter().map(|path| file(path)).collect(),
            ..self
        }
    }

    pub(super) fn handing(peer: &Peer) -> Self {
        Self {
            words: String::new(),
            relay: None,
            mentions: Vec::new(),
            handoff: Some(peer.mention()),
            pictures: Vec::new(),
            files: Vec::new(),
            said: format!(
                "{HANDED}{name}, {agent}{READ_IT}{name}{READ_END}",
                name = peer.name,
                agent = peer.agent.label()
            ),
        }
    }

    pub(super) fn heard(said: &str, parse_relay: bool) -> Self {
        let mut words = said.trim_end();
        let mut mentions = Vec::new();
        let mut handoff = None;
        let mut pictures = Vec::new();
        let mut files = Vec::new();
        loop {
            let (before, line) = words.rsplit_once('\n').unwrap_or(("", words));
            if let Some(mention) = mention_in(line) {
                mentions.push(mention);
            } else if let Some(handed) = handoff_in(line).filter(|_| handoff.is_none()) {
                handoff = Some(handed);
            } else if let Some(path) = line.strip_prefix(PICTURE).filter(|path| !path.is_empty()) {
                pictures.push(picture(path));
            } else if let Some(path) = line.strip_prefix(FILE).filter(|path| !path.is_empty()) {
                files.push(file(path));
            } else {
                break;
            }
            words = before.trim_end();
        }
        mentions.reverse();
        pictures.reverse();
        files.reverse();
        let (words, relay) = if parse_relay {
            match relay_in(words) {
                Some((body, relay)) => (body, Some(relay)),
                None => (words.to_owned(), None),
            }
        } else {
            (words.to_owned(), None)
        };
        Self {
            words,
            relay,
            mentions,
            handoff,
            pictures,
            files,
            said: said.to_owned(),
        }
    }
}

pub(super) fn with_pictures(said: &str, pictures: &[String]) -> String {
    with_lines(said, PICTURE, pictures)
}

fn with_lines(said: &str, start: &str, paths: &[String]) -> String {
    if paths.is_empty() {
        return said.to_owned();
    }
    let lines = paths
        .iter()
        .map(|path| format!("{start}{path}"))
        .collect::<Vec<_>>()
        .join("\n");
    if said.is_empty() {
        lines
    } else {
        format!("{said}\n\n{lines}")
    }
}

fn name_in(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn picture(path: &str) -> ChatPicture {
    ChatPicture {
        name: name_in(path),
        ..ChatPicture::default()
    }
}

pub(super) fn file(path: &str) -> ChatFile {
    ChatFile {
        name: name_in(path),
    }
}

fn named<'peers>(words: &str, peers: &'peers [Peer]) -> Vec<&'peers Peer> {
    if !words.contains('@') {
        return Vec::new();
    }
    let names = crate::names::MentionNames::new(peers.iter().map(|peer| peer.shown.name.as_str()));
    let mut found = Vec::<&Peer>::new();
    for (_, index) in names.find(words) {
        let peer = &peers[index];
        if !found.iter().any(|known| std::ptr::eq(*known, peer)) {
            found.push(peer);
        }
    }
    found
}

fn mention_in(line: &str) -> Option<ChatMention> {
    let (head, name) = line.strip_circumfix(NAMED, '"')?.rsplit_once(DETAILS)?;
    let label = head.strip_prefix(name)?.strip_prefix(" is ")?;
    Some(ChatMention {
        name: name.to_owned(),
        agent: labeled(label),
    })
}

fn handoff_in(line: &str) -> Option<ChatMention> {
    let (head, name) = line
        .strip_circumfix(HANDED, READ_END)?
        .rsplit_once(READ_IT)?;
    let label = head.strip_prefix(name)?.strip_prefix(", ")?;
    Some(ChatMention {
        name: name.to_owned(),
        agent: labeled(label),
    })
}

fn labeled(label: &str) -> String {
    Agent::ALL
        .into_iter()
        .find(|agent| agent.label() == label)
        .map_or_else(String::new, |agent| agent.name().to_owned())
}

fn relay_in(text: &str) -> Option<(String, ChatRelay)> {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix(RELAY_PREFIX) {
        return single_relay(rest);
    }
    if let Some(rest) = trimmed.strip_prefix(RELAY_BATCH_PREFIX) {
        return batch_relay(rest);
    }
    None
}

fn single_relay(rest: &str) -> Option<(String, ChatRelay)> {
    let without_judgment = rest.strip_suffix(RELAY_JUDGMENT_ONE)?;
    let (core, is_project, reply_session) =
        if let Some(before) = without_judgment.strip_suffix(RELAY_PROJECT_REPLY) {
            (before, true, None)
        } else if let Some(before_end) = without_judgment.strip_suffix(RELAY_SESSION_REPLY_END) {
            let (before_reply, sess) = before_end.rsplit_once(RELAY_SESSION_REPLY_START)?;
            (before_reply, false, Some(sess))
        } else {
            (without_judgment, false, None)
        };
    let core = core.strip_suffix('"')?;
    let (from_desc, project, body) = if is_project {
        // Header shape: `<from_desc> in the project "<project>": "<body>`
        let (sender_part, after_proj_in) = split_project_header(core)?;
        let (proj, body) = after_proj_in.split_once("\": \"")?;
        (sender_part, proj.to_owned(), body)
    } else if let Some(sess) = reply_session {
        // Header shape: `<agent> (agent of <person>, session "<sess>"[, folder <f>]): "<body>`
        let (header, body) = split_agent_header(core, Some(sess))?;
        (header, String::new(), body)
    } else if let Some((header, body)) = split_agent_header(core, None) {
        (header, String::new(), body)
    } else {
        let (header, body) = core.split_once(": \"")?;
        (header, String::new(), body)
    };
    let (person, agent, agent_label, session) = parse_sender(from_desc, reply_session);
    if person.is_empty() && agent_label.is_empty() {
        return None;
    }
    Some((
        body.to_owned(),
        ChatRelay {
            person: super::state::start_of(&person, super::MOST_TARGET).to_owned(),
            agent: super::state::start_of(&agent, super::MOST_TARGET).to_owned(),
            agent_label: super::state::start_of(&agent_label, super::MOST_TARGET).to_owned(),
            session: super::state::start_of(&session, super::MOST_TARGET).to_owned(),
            project: super::state::start_of(&project, super::MOST_TARGET).to_owned(),
            count: 0,
        },
    ))
}

fn split_project_header(core: &str) -> Option<(&str, &str)> {
    // Only treat sender as an agent if " (agent of " precedes the first project separator and has no body boundary before it.
    let first_proj = core.find(RELAY_PROJECT_IN)?;
    let before_proj = &core[..first_proj];
    if let Some(agent_idx) = before_proj.find(" (agent of ")
        && !before_proj[..agent_idx].contains(": \"")
        && before_proj.ends_with(')')
    {
        return Some((before_proj, &core[first_proj + RELAY_PROJECT_IN.len()..]));
    }
    if let Some(agent_idx) = core.find(" (agent of ")
        && agent_idx < first_proj
        && !core[..agent_idx].contains(": \"")
    {
        let after = &core[agent_idx..];
        if let Some(pos) = after.find(&format!("){RELAY_PROJECT_IN}")) {
            let split = agent_idx + pos + 1;
            return Some((&core[..split], &core[split + RELAY_PROJECT_IN.len()..]));
        }
    }
    Some((before_proj, &core[first_proj + RELAY_PROJECT_IN.len()..]))
}

fn split_agent_header<'a>(
    core: &'a str,
    reply_session: Option<&str>,
) -> Option<(&'a str, &'a str)> {
    let agent_idx = core.find(" (agent of ")?;
    if core[..agent_idx].contains(": \"") {
        return None;
    }
    let after_start = agent_idx + " (agent of ".len();
    let search_from = if let Some(sess) = reply_session {
        let marker = format!(", session \"{sess}\"");
        let rel = core[after_start..].find(&marker)?;
        after_start + rel + marker.len()
    } else {
        after_start
    };
    let rel_end = core[search_from..].find("): \"")?;
    let header_end = search_from + rel_end + 1;
    Some((&core[..header_end], &core[header_end + ": \"".len()..]))
}

fn batch_relay(rest: &str) -> Option<(String, ChatRelay)> {
    let before_judgment = rest.strip_suffix(RELAY_JUDGMENT_MANY)?;
    let before_reply = before_judgment.strip_suffix(RELAY_PROJECT_REPLY)?;
    let (count_str, after_count) = before_reply.split_once(RELAY_BATCH_MID)?;
    let count: u32 = count_str.parse().ok()?;
    if count < 2 {
        return None;
    }
    let (project, after_project) = after_count.split_once(RELAY_BATCH_FROM)?;
    let (authors, since) = after_project.rsplit_once(RELAY_BATCH_READ)?;
    let since = since.strip_suffix('.')?;
    if since.is_empty() || !since.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((
        String::new(),
        ChatRelay {
            person: super::state::start_of(authors, super::MOST_TARGET).to_owned(),
            agent: String::new(),
            agent_label: String::new(),
            session: String::new(),
            project: super::state::start_of(project, super::MOST_TARGET).to_owned(),
            count,
        },
    ))
}

fn parse_sender(desc: &str, reply_session: Option<&str>) -> (String, String, String, String) {
    if let Some((agent_label, details)) = desc
        .strip_suffix(')')
        .and_then(|s| s.split_once(" (agent of "))
    {
        let (person, session) = if let Some(sess) = reply_session
            && let Some((who, _)) = details.split_once(&format!(", session \"{sess}\""))
        {
            (who.to_owned(), sess.to_owned())
        } else if let Some((who, after_session)) = details.split_once(", session \"") {
            let sess = if let Some((name, _)) = after_session.split_once("\", folder ") {
                name
            } else {
                after_session.strip_suffix('"').unwrap_or(after_session)
            };
            (who.to_owned(), sess.to_owned())
        } else {
            (details.to_owned(), String::new())
        };
        let person = if person == "the person" {
            String::new()
        } else {
            person
        };
        let agent = labeled(agent_label);
        return (person, agent, agent_label.to_owned(), session);
    }
    (desc.to_owned(), String::new(), String::new(), String::new())
}
