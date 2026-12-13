use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{
    ChatAnswer, ChatBody, ChatCommand, ChatFacts, ChatNow, ChatOption, ChatPerson, ChatPicture,
    ChatQuestion, ChatSource, ChatState, MOST_CALLS, MOST_OPTIONS, MOST_OUTPUT, MOST_TARGET,
    MOST_TEXT, ToolDetail, ToolState,
    antigravity::Antigravity,
    claude::Claude,
    codex::Codex,
    copilot::Copilot,
    mention::Message,
    state::{Chat, ends_of, start_of},
};
use crate::terminal::{MOST_MESSAGE_FILES, TerminalFace};

pub(super) trait Agent: Send {
    fn name(&self) -> &'static str;

    fn apply(&mut self, chat: &mut Chat, event: &Value) -> Vec<String>;

    fn lost(&mut self, chat: &mut Chat) -> Vec<String>;

    fn back(&mut self, chat: &mut Chat);

    fn relinked(&mut self, _chat: &mut Chat) {}

    fn is_linked(&self) -> bool;

    fn retry(&mut self);

    fn takes(&self, _text: &str) -> bool {
        true
    }

    fn has(&self, queued: &str) -> bool;

    fn decision(
        &mut self,
        chat: &mut Chat,
        ask: &str,
        answer: &ChatAnswer,
        by: Option<&ChatPerson>,
    ) -> Option<Value>;

    fn answered(&mut self, chat: &mut Chat, ask: &str, decision: &Value) -> bool;

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value>;

    fn stop(&mut self, chat: &mut Chat) -> Stop;

    fn change(&mut self, _line: &str) -> Option<Value> {
        None
    }

    fn settings(&mut self, _chat: &mut Chat) -> Option<Value> {
        None
    }

    fn set(&mut self, _chat: &mut Chat, _key: &str, _value: &str) -> Option<Value> {
        None
    }

    fn conversation(&self) -> Option<&str> {
        None
    }

    fn works_in(&self) -> TerminalFace {
        TerminalFace::Terminal
    }

    fn runs<'a>(&'a self, _facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        None
    }

    fn plan(&self) -> Option<std::sync::Arc<crate::agents::GroupedPlan>> {
        None
    }
}

pub(super) enum Stop {
    Decisions(Vec<(String, Value)>),
    Command(Value),
    Nothing,
}

pub(super) fn named(name: &str) -> Option<Box<dyn Agent>> {
    match name {
        Claude::NAME => Some(Box::new(Claude::default())),
        Codex::NAME => Some(Box::new(Codex::default())),
        Copilot::NAME => Some(Box::new(Copilot::default())),
        Antigravity::NAME => Some(Box::new(Antigravity::default())),
        _ => None,
    }
}

// JSON-RPC correlates responses by both the value and the type of the ID.
pub(super) fn ask_name(request: &Value) -> Option<String> {
    match request {
        Value::Number(number) => Some(format!("r{number}")),
        Value::String(name) if !name.is_empty() => Some(format!("s{name}")),
        _ => None,
    }
}

pub(super) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(super) fn words(value: &Value, key: &str) -> Option<String> {
    Some(text(value, key))
        .filter(|words| !words.is_empty())
        .map(|words| start_of(words, MOST_TARGET).to_owned())
}

pub(super) fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

pub(super) fn person(said: &str, by: Option<ChatPerson>) -> ChatBody {
    pictured(said, by, Vec::new())
}

pub(super) fn pictured(said: &str, by: Option<ChatPerson>, pictures: Vec<ChatPicture>) -> ChatBody {
    let heard = Message::heard(said, by.is_none());
    ChatBody::Person {
        text: ends_of(&heard.words, MOST_TEXT),
        by,
        relay: heard.relay,
        mentions: heard.mentions,
        handoff: heard.handoff,
        pictures: heard
            .pictures
            .into_iter()
            .chain(pictures)
            .take(MOST_MESSAGE_FILES)
            .collect(),
        files: heard.files.into_iter().take(MOST_MESSAGE_FILES).collect(),
    }
}

pub(super) fn answer(words: &str, live: bool) -> ChatBody {
    ChatBody::Text {
        text: start_of(words, MOST_TEXT).to_owned(),
        live,
    }
}

pub(super) fn reasoning(words: &str, live: bool) -> ChatBody {
    ChatBody::Reasoning {
        text: start_of(words, MOST_TEXT).to_owned(),
        live,
    }
}

pub(super) fn native_command(name: &str) -> ChatCommand {
    ChatCommand {
        name: name.to_owned(),
        description: String::new(),
        origin: "builtin".to_owned(),
        hint: String::new(),
        opens: None,
        terminal: false,
    }
}

pub(super) fn sources<'a>(entries: impl Iterator<Item = &'a Value>) -> Vec<ChatSource> {
    let mut sources = Vec::new();
    for entry in entries.take(64).filter(|entry| visible_content(entry)) {
        let address = text(entry, "url");
        let Some(url) = web_source(address) else {
            continue;
        };
        if sources
            .iter()
            .any(|known: &ChatSource| known.url == address)
        {
            continue;
        }
        let title = text(entry, "title").trim();
        let label = if title.is_empty() || title.chars().any(crate::links::is_hidden) {
            url.host_str().unwrap_or_default()
        } else {
            title
        };
        sources.push(ChatSource {
            label: start_of(label, MOST_TARGET).to_owned(),
            url: address.to_owned(),
        });
        if sources.len() == 16 {
            break;
        }
    }
    sources
}

pub(super) fn visible_content(block: &Value) -> bool {
    block
        .pointer("/annotations/audience")
        .is_none_or(|audience| {
            audience
                .as_array()
                .is_some_and(|roles| roles.iter().any(|role| role == "user"))
        })
}

fn web_source(address: &str) -> Option<url::Url> {
    if address.len() > 2048 || address.contains(char::is_whitespace) || address.contains('\\') {
        return None;
    }
    let url = url::Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let private = url.query_pairs().any(|(key, _)| private_key(&key))
        || url.fragment().is_some_and(|fragment| {
            url::form_urlencoded::parse(fragment.as_bytes()).any(|(key, _)| private_key(&key))
        });
    // A source can be opened from another device; a loopback address there is not this source.
    (!private
        && crate::links::decide(address, Some("session host")).action
            == crate::links::LinkAction::Open)
        .then_some(url)
}

fn private_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "cookie",
        "private_key",
        "signature",
        "credential",
        "session",
        "authorization",
        "api_key",
        "apikey",
        "api-key",
    ]
    .iter()
    .any(|part| key.contains(part))
        || matches!(key.as_str(), "key" | "sig" | "auth" | "code")
}

pub(super) fn mcp_text(value: &str) -> &str {
    let text = start_of(value.trim(), MOST_OUTPUT);
    if text.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with(['{', '['])
            || line.contains("-----BEGIN ")
            || line
                .split_once([':', '='])
                .is_some_and(|(key, _)| private_key(key.trim()))
    }) || text.split_whitespace().any(|word| {
        word.eq_ignore_ascii_case("bearer")
            || word.split_once(':').is_some_and(|(scheme, rest)| {
                scheme.eq_ignore_ascii_case("data") && rest.contains(',')
                    || (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                        && web_source(word).is_none()
            })
            || word.len() > 160
                && word
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"+/=_-".contains(&c))
    }) {
        return "";
    }
    text
}

pub(super) fn mcp(server: &str, tool: &str, arguments: &Value) -> ToolDetail {
    // Arguments and results are arbitrary MCP payloads. Only project readable fields, never serialize them.
    let input = [
        "query", "pattern", "path", "filename", "owner", "repo", "name", "title", "url",
    ]
    .into_iter()
    .filter_map(|key| {
        let value = mcp_text(text(arguments, key));
        (!value.is_empty() && (key != "url" || web_source(value).is_some()))
            .then(|| format!("{key}: {}", start_of(value, MOST_TARGET)))
    })
    .collect::<Vec<_>>()
    .join("\n");
    ToolDetail::Mcp {
        server: start_of(mcp_text(server), MOST_TARGET).to_owned(),
        tool: start_of(mcp_text(tool), MOST_TARGET).to_owned(),
        input,
        output: String::new(),
        error: String::new(),
        ms: None,
    }
}

pub(super) fn show_state(chat: &mut Chat, linked: bool, working: bool, now: Option<ChatNow>) {
    let (state, now) = if !linked {
        (ChatState::Away, None)
    } else if !chat.asks().is_empty() {
        (ChatState::Asking, None)
    } else if working {
        (ChatState::Working, now)
    } else {
        (ChatState::Idle, None)
    };
    chat.set_state(state, now);
}

pub(super) fn remember(items: &mut HashMap<String, String>, chat: &Chat, call: &str, item: String) {
    if items.len() >= MOST_CALLS {
        let shown = chat
            .items()
            .iter()
            .map(|item| item.id.as_str())
            .collect::<HashSet<_>>();
        items.retain(|_, item| shown.contains(item.as_str()));
    }
    items.insert(call.to_owned(), item);
}

// A withdrawal can precede the first fragment. Keep the ID in the bounded
// index so a delayed event cannot create the row again. Tool calls share
// this index and must survive a text withdrawal.
pub(super) fn retract(items: &mut HashMap<String, String>, chat: &mut Chat, id: &str) {
    if id.is_empty() || id.len() > MOST_TARGET {
        return;
    }
    if let Some(item) = items.get(id) {
        if matches!(
            chat.body(item),
            Some(ChatBody::Text { .. } | ChatBody::Reasoning { .. })
        ) {
            chat.remove(item);
        }
    } else {
        remember(items, chat, id, String::new());
    }
}

pub(super) fn writing(chat: &Chat) -> bool {
    chat.items()
        .iter()
        .rev()
        .take_while(|item| !matches!(item.body, ChatBody::Turn { .. }))
        .any(|item| matches!(item.body, ChatBody::Text { live: true, .. }))
}

pub(super) fn question(question: &Value, multiple: bool) -> ChatQuestion {
    ChatQuestion {
        question: start_of(text(question, "question"), MOST_TARGET * 2).to_owned(),
        header: start_of(text(question, "header"), MOST_TARGET).to_owned(),
        options: list(question, "options")
            .take(MOST_OPTIONS)
            .map(|option| ChatOption {
                label: start_of(text(option, "label"), MOST_TARGET).to_owned(),
                description: start_of(text(option, "description"), MOST_TARGET * 2).to_owned(),
            })
            .collect(),
        multiple,
    }
}

pub(super) fn open_items(chat: &Chat) -> Vec<String> {
    chat.items()
        .iter()
        .filter_map(|item| match &item.body {
            ChatBody::Tool { tool } if tool.state.is_open() => Some(item.id.clone()),
            ChatBody::Text { live: true, .. } | ChatBody::Reasoning { live: true, .. } => {
                Some(item.id.clone())
            }
            _ => None,
        })
        .collect()
}

pub(super) fn stop_open(chat: &mut Chat) {
    stop_except(chat, |_| false);
}

pub(super) fn stop_except(chat: &mut Chat, keep: impl Fn(&str) -> bool) {
    for item in open_items(chat) {
        if keep(&item) {
            continue;
        }
        if chat.tool(&item).is_some() {
            chat.change_tool(&item, |tool| tool.state = ToolState::Stopped);
        } else {
            chat.finish_text(&item);
        }
    }
}

const SEPARATORS: [char; 2] = ['/', '\\'];

pub(super) struct Places {
    folder: Option<String>,
    home: Option<String>,
}

impl Places {
    pub(super) fn of(chat: &Chat) -> Self {
        Self {
            folder: chat.facts().folder.clone(),
            home: chat.home().map(str::to_owned),
        }
    }

    pub(super) fn file(&self, path: &str) -> String {
        if path.is_empty() {
            return String::new();
        }
        let folder = self
            .folder
            .as_deref()
            .and_then(|folder| self.place(folder, None));
        let Some(file) = self.place(path, folder.clone()) else {
            return path.to_owned();
        };
        if folder.is_some_and(|folder| file.is_in(&folder)) {
            return file
                .names
                .last()
                .map_or_else(|| path.to_owned(), |name| (*name).to_owned());
        }
        let separator = if path.contains('\\') { "\\" } else { "/" };
        match self.home().filter(|home| file.is_in(home)) {
            Some(home) => std::iter::once("~")
                .chain(file.names[home.names.len()..].iter().copied())
                .collect::<Vec<_>>()
                .join(separator),
            None => file.shown(separator),
        }
    }

    fn home(&self) -> Option<Place<'_>> {
        let (start, rest) = rooted(self.home.as_deref()?)?;
        Some(Place::at(start).along(rest))
    }

    fn place<'a>(&'a self, path: &'a str, from: Option<Place<'a>>) -> Option<Place<'a>> {
        if is_home(path) {
            return Some(self.home()?.along(&path[1..]));
        }
        match rooted(path) {
            Some((start, rest)) => Some(Place::at(start).along(rest)),
            None => Some(from?.along(path)),
        }
    }
}

fn is_home(path: &str) -> bool {
    path.strip_prefix('~')
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(SEPARATORS))
}

fn rooted(path: &str) -> Option<(&str, &str)> {
    let bytes = path.as_bytes();
    if path.starts_with(r"\\") {
        Some(path.split_at(2))
    } else if path.starts_with(SEPARATORS) {
        Some(path.split_at(1))
    } else if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(path.split_at(2))
    } else {
        None
    }
}

#[derive(Clone)]
struct Place<'a> {
    start: &'a str,
    names: Vec<&'a str>,
}

impl<'a> Place<'a> {
    const fn at(start: &'a str) -> Self {
        Self {
            start,
            names: Vec::new(),
        }
    }

    fn along(mut self, path: &'a str) -> Self {
        for name in path.split(SEPARATORS) {
            match name {
                "" | "." => {}
                ".." => {
                    self.names.pop();
                }
                name => self.names.push(name),
            }
        }
        self
    }

    fn is_in(&self, folder: &Place<'_>) -> bool {
        let windows = self.start != "/";
        let same = |one: &str, other: &str| {
            if windows {
                one.to_lowercase() == other.to_lowercase()
            } else {
                one == other
            }
        };
        same(self.start, folder.start)
            && self.names.len() >= folder.names.len()
            && self
                .names
                .iter()
                .zip(&folder.names)
                .all(|(name, folder)| same(name, folder))
    }

    fn shown(&self, separator: &str) -> String {
        let names = self.names.join(separator);
        if self.start.ends_with(SEPARATORS) {
            format!("{}{names}", self.start)
        } else {
            format!("{}{separator}{names}", self.start)
        }
    }
}

pub(super) fn is_command(text: &str) -> bool {
    text.trim_start().starts_with('/')
}

pub(super) fn plan_command(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix("/plan")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}
