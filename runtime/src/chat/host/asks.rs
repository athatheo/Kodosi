//! The open questions of an agent. Each holds what the agent hears for an answer, and the one who
//! waits for it.

use serde_json::Value;
use tokio::sync::oneshot;

use super::{
    MOST_OUTPUT, MOST_TARGET, cut::start_of, mcp::called_with, mention::person, places::Places,
    state::Chat,
};
use crate::chat::{
    items::ChatPerson,
    questions::{AskAlways, AskBody, ChatAnswer, ChatAsk, ChatPick},
    steps::{ChatTool, ToolDetail, ToolKind, ToolState},
};
use crate::text::Text;

pub(super) const MOST_ASKS: usize = 16;
const MOST_ANSWERED: usize = 32;

pub(super) fn ask_name(request: &Value) -> Option<String> {
    match request {
        Value::Number(number) => Some(format!("r{number}")),
        Value::String(name) if !name.is_empty() => Some(format!("s{name}")),
        _ => None,
    }
}

/// The words that a person gave with a refusal.
pub(super) fn refusal_words(answer: &ChatAnswer) -> Option<&str> {
    match answer {
        ChatAnswer::Deny { text } => text
            .as_deref()
            .map(str::trim)
            .filter(|words| !words.is_empty()),
        _ => None,
    }
}

pub(super) fn answers_all(answers: &[Vec<ChatPick>], questions: usize) -> bool {
    answers.len() == questions
        && !answers
            .iter()
            .any(|given| given.iter().all(ChatPick::is_blank))
}

/// How a yes goes to the agent.
pub(super) enum Reply {
    Hears(Value),
    /// It does not wait, so the answer is the next message to it.
    Message(&'static str),
}

/// What an answer makes of the fields of a question.
pub(super) enum Filled {
    Hears(Value),
    /// It is something else than an answer, such as a no.
    Not,
    /// It does not fit, so the question stays open.
    Wrong,
}

/// The fields of a question that a person fills in.
pub(super) trait Fields: Send {
    fn fill(&self, answer: &ChatAnswer) -> Filled;

    /// The answers as the step of the question shows them.
    fn shown(&self, _hears: &Value) -> Vec<Text> {
        Vec::new()
    }
}

/// A question of the agent, with what it hears for each answer. Nobody hears `Null`: Kodosi asks
/// some questions by itself.
pub(super) struct Ask {
    /// The agent's own name for it. It can use the same one again after a reconnect.
    pub(super) id: String,
    /// The agent's call that waits for the answer.
    pub(super) call: String,
    /// The step that shows this call.
    pub(super) item: Option<String>,
    /// The agent's name for the helper that asks.
    pub(super) helper: String,
    pub(super) body: AskBody,
    pub(super) yes: Vec<(ChatAnswer, Reply)>,
    pub(super) fields: Option<Box<dyn Fields>>,
    pub(super) no: Option<Value>,
    /// A no with the words of the person. Without it they are the next message.
    pub(super) no_because: Option<fn(&str) -> Value>,
    /// The person stops the turn. Without it only the end of the turn closes the question.
    pub(super) stop: Option<Value>,
    /// How the step goes on after a yes, and after a no.
    pub(super) then: [ToolState; 2],
}

/// What an answer means to a question.
struct Meaning<'a> {
    goes_on: bool,
    hears: Value,
    /// Words that the agent hears with a no.
    said: Option<&'a str>,
    /// Words that are the next message to the agent.
    next: Option<&'a str>,
}

impl<'a> Meaning<'a> {
    const fn yes(hears: Value, next: Option<&'a str>) -> Self {
        Self {
            goes_on: true,
            hears,
            said: None,
            next,
        }
    }
}

impl Ask {
    pub(super) fn new(id: &str, call: &str, item: Option<String>, body: AskBody) -> Self {
        Self {
            id: id.to_owned(),
            call: call.to_owned(),
            item,
            helper: String::new(),
            body,
            yes: Vec::new(),
            fields: None,
            no: None,
            no_because: None,
            stop: None,
            then: [ToolState::Running, ToolState::Denied],
        }
    }

    pub(super) const fn is_permission(&self) -> bool {
        matches!(self.body, AskBody::Permission { .. })
    }

    /// `None` when the question does not take this answer.
    fn meaning<'a>(&self, answer: &'a ChatAnswer) -> Option<Meaning<'a>> {
        match self.fields.as_ref().map(|fields| fields.fill(answer)) {
            Some(Filled::Hears(hears)) => return Some(Meaning::yes(hears, None)),
            Some(Filled::Wrong) => return None,
            Some(Filled::Not) | None => {}
        }
        if let Some((_, reply)) = self.yes.iter().find(|(yes, _)| yes == answer) {
            return Some(match reply {
                Reply::Hears(hears) => Meaning::yes(hears.clone(), None),
                Reply::Message(words) => Meaning::yes(Value::Null, Some(words)),
            });
        }
        let ChatAnswer::Deny { .. } = answer else {
            return None;
        };
        let words = refusal_words(answer);
        let because = words.zip(self.no_because);
        Some(Meaning {
            goes_on: false,
            hears: match because {
                Some((words, because)) => because(words),
                None => self.no.clone()?,
            },
            said: words.filter(|_| because.is_some()),
            next: words.filter(|_| because.is_none()),
        })
    }
}

struct Open {
    /// The name that a person's answer carries, so that it reaches no later question.
    shown: String,
    ask: Ask,
    waits: Option<oneshot::Sender<Value>>,
}

#[derive(Default)]
pub(super) struct Asks {
    open: Vec<Open>,
    /// The answers for which nobody waited yet, by the agent's name for the question.
    answered: Vec<(String, Value)>,
}

impl Asks {
    pub(super) fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    pub(super) fn has_room(&self, id: &str) -> bool {
        let known = self.iter().any(|ask| ask.id == id);
        !id.is_empty() && (known || self.open.len() < MOST_ASKS)
    }

    /// The name for a request of the agent, if the question has room.
    pub(super) fn name(&self, request: &Value) -> Option<String> {
        ask_name(request).filter(|name| self.has_room(name))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Ask> {
        self.open.iter().map(|open| &open.ask)
    }

    pub(super) fn shown(&self) -> Vec<ChatAsk> {
        let shown = self.open.iter().map(|open| ChatAsk {
            id: open.shown.clone(),
            item: open.ask.item.clone(),
            body: open.ask.body.clone(),
        });
        shown.collect()
    }

    /// Hand over the answer immediately or later. Closing the question releases the sender.
    pub(super) fn wait(&mut self, id: &str, waits: oneshot::Sender<Value>) {
        if let Some(open) = self.open.iter_mut().find(|open| open.ask.id == id) {
            open.waits = Some(waits);
        } else if let Some(at) = self.answered.iter().position(|(ask, _)| ask == id) {
            drop(waits.send(self.answered.remove(at).1));
        }
    }

    pub(super) fn forget_answers(&mut self) {
        self.answered.clear();
    }

    fn reply(&mut self, open: Open, hears: Value) {
        if hears.is_null() {
            return;
        }
        let unheard = match open.waits {
            Some(waits) => waits.send(hears).err(),
            None => Some(hears),
        };
        if let Some(hears) = unheard
            && self.answered.len() < MOST_ANSWERED
        {
            self.answered.push((open.ask.id, hears));
        }
    }
}

impl Chat {
    pub(super) fn ask(&mut self, mut ask: Ask) {
        // Two files can have one name, and a person decides about this one.
        if let AskBody::Permission { tool, .. } = &mut ask.body
            && let Some(ToolDetail::Change { files }) = &tool.detail
        {
            let places = Places::of(self);
            let files = files.iter().map(|file| places.whole(&file.path));
            let files = files.collect::<Vec<_>>().join(", ");
            tool.target = start_of(&files, MOST_TARGET).to_owned();
        }
        if let Some(item) = &ask.item {
            self.change_tool(item, |tool| {
                tool.state = ToolState::Asking;
                match &ask.body {
                    AskBody::Question { questions } => {
                        tool.detail = Some(ToolDetail::questions(questions.clone()));
                    }
                    AskBody::Plan { text, .. } => {
                        tool.detail = Some(ToolDetail::Plan { text: text.clone() });
                    }
                    AskBody::Permission { .. } | AskBody::Terminal => {}
                }
            });
        }
        self.asks.answered.retain(|(id, _)| *id != ask.id);
        self.asks.open.retain(|open| open.ask.id != ask.id);
        self.asks.open.push(Open {
            shown: uuid::Uuid::now_v7().to_string(),
            ask,
            waits: None,
        });
    }

    /// Answers a question. `Some(false)` when it does not take this answer, and `None` when it is
    /// not open any more.
    pub(super) fn answer(
        &mut self,
        shown: &str,
        answer: &ChatAnswer,
        by: Option<&ChatPerson>,
    ) -> Option<bool> {
        let at = self.asks.open.iter().position(|open| open.shown == shown)?;
        let Some(meaning) = self.asks.open[at].ask.meaning(answer) else {
            return Some(false);
        };
        if let Some(words) = meaning.next
            && !self.say_next(words, by)
        {
            return Some(false);
        }
        let open = self.asks.open.remove(at);
        let [yes, no] = open.ask.then;
        if meaning.goes_on {
            self.settle(&open.ask, yes, Some(&meaning.hears));
        } else {
            self.settle(&open.ask, no, None);
        }
        if let Some(words) = meaning.said {
            self.senders.note(&open.ask.call, by);
            self.push(crate::clock::now_ms(), person(words, by.cloned()));
        }
        self.asks.reply(open, meaning.hears);
        Some(true)
    }

    /// Answers the open questions with a stop. `false` when there are none, or when one of them
    /// only closes with the turn.
    pub(super) fn refuse_asks(&mut self) -> bool {
        if self.asks.is_empty() || self.asks.iter().any(|ask| ask.stop.is_none()) {
            return false;
        }
        for mut open in std::mem::take(&mut self.asks.open) {
            self.settle(&open.ask, open.ask.then[1], None);
            let stop = open.ask.stop.take().unwrap_or_default();
            self.asks.reply(open, stop);
        }
        true
    }

    /// The agent has its answer from somewhere else, or took the question back. `how` says how the
    /// step goes on, and what the agent heard.
    pub(super) fn end_ask(
        &mut self,
        is: impl Fn(&Ask) -> bool,
        how: impl FnOnce(&Ask) -> (ToolState, Option<Value>),
    ) {
        if let Some(at) = self.asks.open.iter().position(|open| is(&open.ask)) {
            let open = self.asks.open.remove(at);
            let (state, heard) = how(&open.ask);
            self.settle(&open.ask, state, heard.as_ref());
        }
    }

    /// Closes questions whose steps say by themselves how they went on.
    pub(super) fn close_asks(&mut self, over: impl Fn(&Ask) -> bool) {
        self.asks.open.retain(|open| !over(&open.ask));
    }

    fn settle(&mut self, ask: &Ask, state: ToolState, heard: Option<&Value>) {
        let Some(item) = &ask.item else { return };
        let fields = ask.fields.as_ref().zip(heard);
        let given = fields.map_or_else(Vec::new, |(fields, heard)| fields.shown(heard));
        self.change_tool(item, |tool| {
            if tool.state == ToolState::Asking {
                tool.state = state;
            }
            if let Some(ToolDetail::Question { answers, .. }) = &mut tool.detail
                && !given.is_empty()
            {
                *answers = given;
            }
        });
    }
}

impl AskBody {
    // Permission cards show a command once in the scrollable detail. Keep the
    // tool's short display target separate from the action to approve. Other tools
    // show their arguments there.
    pub(super) fn permission(
        mut tool: ChatTool,
        command: Option<&str>,
        arguments: &Value,
        always: Option<AskAlways>,
        helper: String,
        reason: &str,
    ) -> Option<Self> {
        if command.is_some()
            || tool.kind == ToolKind::Command
            || matches!(tool.detail, Some(ToolDetail::Command { .. }))
        {
            let command = match command {
                Some(command) => command,
                // A request can refer to an earlier tool call without repeating
                // the command. A preview near the byte limit may have been cut.
                None => match &tool.detail {
                    Some(ToolDetail::Command { command, .. })
                        if command.len() <= MOST_OUTPUT - 4 =>
                    {
                        command
                    }
                    _ => return None,
                },
            };
            if command.trim().is_empty() || command.len() > MOST_OUTPUT {
                return None;
            }
            tool.kind = ToolKind::Command;
            tool.target.clear();
            tool.detail = Some(ToolDetail::command(command));
        } else if tool.kind == ToolKind::Other {
            if let Some(ToolDetail::Mcp {
                server, tool: name, ..
            }) = &tool.detail
            {
                tool.target = format!("{server} · {name}");
            }
            let given = called_with(arguments);
            if !given.is_empty() {
                tool.detail = Some(ToolDetail::command(&given));
            }
        }
        tool.state = ToolState::Asking;
        Some(Self::Permission {
            tool: Box::new(tool),
            always,
            helper,
            reason: start_of(reason.trim(), MOST_TARGET * 2).to_owned(),
        })
    }
}
