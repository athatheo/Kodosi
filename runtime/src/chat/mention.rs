use std::sync::Arc;

use super::{ChatFile, ChatMention, ChatPeer, ChatPicture, ChatRelay, relay};
use crate::agents::Agent;

const NAMED: &str = "[Kodosi] @";
const DETAILS: &str = " in a Kodosi session. Details: kodosi session info \"";
const HANDED: &str = "[Kodosi] Hand-off: continue the work of @";
const READ_IT: &str = " in a Kodosi session. Read its conversation: kodosi session read \"";
const READ_END: &str = "\" --conversation";
const PICTURE: &str = "[Kodosi] The person sent a picture. Read this file to see it: ";
const FILE: &str = "[Kodosi] The person sent a file: ";

pub(crate) type Peers = Arc<Vec<Peer>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Peer {
    pub(crate) shown: ChatPeer,
    pub(crate) name: String,
    pub(crate) agent: Agent,
}

impl Peer {
    pub(crate) fn new(shown: ChatPeer, agent: Agent) -> Self {
        Self {
            name: relay::name(&shown.name),
            shown,
            agent,
        }
    }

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
            match relay::parse(words) {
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

pub(super) fn labeled(label: &str) -> String {
    Agent::ALL
        .into_iter()
        .find(|agent| agent.label() == label)
        .map_or_else(String::new, |agent| agent.name().to_owned())
}
