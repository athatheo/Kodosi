//! The messages of people to Claude, and what became of them.

use serde_json::{Value, json};
use tokio::time::{Duration, Instant};

use super::{Claude, NO_CONTENT};
use crate::{
    chat::{
        host::{
            MOST_TEXT,
            agents::bodies::{answer, failed_note, own_words},
            cut::joined,
            json::{parts, text},
            mention::{pictured, with_attached_pictures},
            pictures,
            state::Chat,
        },
        items::{ChatBody, ChatGiven},
    },
    text::without_escapes,
};

const PROMPT_RECEIPT_LIMIT: Duration = Duration::from_mins(1);
/// The answer to `/context` begins so.
const CONTEXT: &str = "Context usage";
pub(super) const RENAME: &str = "/rename ";
const STOPPED: [&str; 2] = [
    "the prompt was removed from the queue before it ran",
    "the session was stopped and nobody has sent input since",
];

/// A message that Claude has.
pub(super) struct Handed {
    pub(super) n: u64,
    pub(super) queued: String,
    pub(super) text: String,
    pub(super) receipt: Receipt,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Receipt {
    /// A command runs, and nothing else goes out.
    Command,
    /// It takes longer, so the chat says that Claude works.
    Works,
    /// A command shows something in the terminal until somebody closes it. The next command waits.
    View,
    /// A command offers a choice in the terminal. Whatever comes next ends it.
    Choice,
    Prompt,
    Accepted(Instant),
    Unconfirmed,
}

impl Receipt {
    pub(super) const fn is_command(self) -> bool {
        matches!(
            self,
            Self::Command | Self::Works | Self::View | Self::Choice
        )
    }
}

pub(super) fn between<'a>(row: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let after = &row[row.find(start)? + start.len()..];
    Some(&after[..after.find(end)?])
}

impl Claude {
    /// What waits for Claude goes to it, as far as it takes something now. A command goes alone.
    pub(super) fn hand_over(&mut self, chat: &mut Chat) -> Vec<Value> {
        let runs = self.holds(|receipt| matches!(receipt, Receipt::Command | Receipt::Works));
        if self.switches || self.compacting || runs || !chat.asks.is_empty() {
            return Vec::new();
        }
        let waits =
            self.holds(|receipt| !matches!(receipt, Receipt::Choice | Receipt::Unconfirmed));
        let mut into_turn = self.turn.is_some() || waits;
        if !into_turn && let Some(next) = chat.queue.next(false).filter(|next| next.is_command()) {
            let (queued, text) = (next.shown.id.clone(), next.said.clone());
            return vec![self.hand(chat, queued, text, Receipt::Command)];
        }
        let mut commands = Vec::new();
        while let Some(next) = chat.queue.next(into_turn).filter(|next| !next.is_command()) {
            let queued = next.shown.id.clone();
            let text = with_attached_pictures(&next.said, &next.pictured);
            let given = if into_turn {
                ChatGiven::Step
            } else {
                ChatGiven::Turn
            };
            commands.push(self.hand(chat, queued.clone(), text, Receipt::Prompt));
            chat.give(&queued, given);
            into_turn = true;
        }
        commands
    }

    fn hand(&mut self, chat: &mut Chat, queued: String, text: String, receipt: Receipt) -> Value {
        self.sent += 1;
        chat.queue.goes_out(&queued);
        let what = if receipt == Receipt::Command {
            "command"
        } else {
            "prompt"
        };
        let command = json!({"do": what, "n": self.sent, "text": text});
        self.handed.push_back(Handed {
            n: self.sent,
            queued,
            text,
            receipt,
        });
        command
    }

    fn holds(&self, is: impl Fn(Receipt) -> bool) -> bool {
        self.handed.iter().any(|handed| is(handed.receipt))
    }

    /// The message that the link speaks of.
    fn handed_in(&mut self, event: &Value) -> Option<&mut Handed> {
        let n = event["n"].as_u64()?;
        self.handed.iter_mut().find(|handed| handed.n == n)
    }

    /// When the link reconnects, treat a message as undelivered if Claude accepted it long ago without recording it.
    pub(super) fn wait_on(&mut self, chat: &mut Chat) {
        // The next step can be minutes away. Count only idle time since acceptance
        // toward the transcript timeout. Exclude time spent waiting for a tool.
        let busy = self.turn.is_some() || self.compacting || !chat.asks.is_empty();
        self.handed.retain_mut(|item| {
            match item.receipt {
                Receipt::Accepted(_) if busy => {
                    item.receipt = Receipt::Accepted(Instant::now() + PROMPT_RECEIPT_LIMIT);
                }
                Receipt::Accepted(until) if Instant::now() >= until => {
                    chat.queue.unconfirm(&item.queued);
                    item.receipt = Receipt::Unconfirmed;
                }
                Receipt::Unconfirmed => return chat.queue.has_returned(&item.queued),
                _ => {}
            }
            true
        });
    }

    /// Whether something that a command opened in the terminal closes with an Escape.
    pub(super) fn close_view(&mut self, chat: &mut Chat, queued: &str) -> bool {
        let mut handed = self.handed.iter();
        let Some(index) = handed.position(|handed| handed.queued == queued) else {
            return false;
        };
        let receipt = self.handed[index].receipt;
        if receipt == Receipt::Choice {
            self.handed.remove(index);
            chat.queue.remove(queued);
        }
        matches!(receipt, Receipt::View | Receipt::Choice)
    }

    /// Something that a person wrote is in the conversation. It has the number of a message when it
    /// comes from the chat.
    pub(super) fn prompt(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let words = event["said"].as_str().map_or_else(
            || {
                let blocks = parts(event, "text");
                joined(blocks.map(|block| text(block, "text")), "\n", MOST_TEXT)
            },
            str::to_owned,
        );
        // An older record does not say who wrote a message.
        if event["unsigned"] == true && !is_prompt(&words) {
            return;
        }
        let pictures = pictures::all(parts(event, "image"));
        if !words.is_empty() || !pictures.is_empty() {
            let handed = event["n"].as_u64().and_then(|n| {
                let index = self.handed.iter().position(|handed| handed.n == n)?;
                self.handed.remove(index)
            });
            // Kodosi names a conversation so. In the record nothing tells it from a person.
            self.renaming = handed.is_none() && words.starts_with(RENAME);
            if !self.renaming {
                self.end_writing(chat);
                // From the record it is `id`, because the chat knows the `uuid` of the row by then.
                let id = [text(event, "uuid"), text(event, "id")].concat();
                let queued = handed.map(|handed| handed.queued);
                chat.said(&id, queued, at, |by| pictured(&words, by, pictures));
            }
        }
    }

    /// What a command answered. The command itself comes as words of the person who ran it.
    pub(super) fn answered(&mut self, chat: &mut Chat, row: &str, at: u64) {
        if let Some(output) = between(row, "<local-command-stdout>", "</local-command-stdout>") {
            let output = without_escapes(output);
            let output = output.trim();
            let named = std::mem::take(&mut self.renaming);
            if !named && !output.is_empty() && output != NO_CONTENT {
                let item = chat.push(at, answer(output, false));
                self.context = output.starts_with(CONTEXT).then_some(item);
            }
        } else if let Some(error) =
            between(row, "<local-command-stderr>", "</local-command-stderr>")
        {
            let error = without_escapes(error);
            chat.push(at, failed_note(own_words(error.trim()), ""));
        }
    }

    /// What `/context` shows, as Claude writes it for itself: with tables in place of the signs that
    /// its terminal draws. The terminal shows the first one, and the others only after `/context all`.
    pub(super) fn context_table(&mut self, chat: &mut Chat, written: &str, at: u64) {
        let said = chat.items().iter().rev().find_map(|item| match &item.body {
            ChatBody::Person { text, .. } => Some(text.as_str()),
            _ => None,
        });
        let all = said.is_some_and(|words| words.ends_with(" all"));
        let others = written.match_indices("\n### ").nth(1).filter(|_| !all);
        let shown = others.map_or(written, |(start, _)| &written[..start]);
        let table = answer(shown.trim(), false);
        let last = chat.items().last().map(|item| &item.id);
        match self.context.take().filter(|signs| last == Some(signs)) {
            Some(signs) => chat.put(&signs, table),
            None => drop(chat.push(at, table)),
        }
    }

    /// Whether a command takes its time.
    pub(super) fn runs_command(&self) -> bool {
        self.holds(|receipt| receipt == Receipt::Works)
    }

    pub(super) fn works_on(&mut self, chat: &mut Chat, event: &Value) {
        if let Some(handed) = self.handed_in(event) {
            handed.receipt = Receipt::Works;
            chat.give(&handed.queued, ChatGiven::Turn);
        }
    }

    pub(super) fn waits(&mut self, chat: &mut Chat, event: &Value) {
        if let Some(handed) = self.handed_in(event) {
            handed.receipt = if event["choice"] == true {
                Receipt::Choice
            } else {
                Receipt::View
            };
            chat.queue.in_terminal(&handed.queued);
        }
    }

    /// Claude says what became of a message.
    pub(super) fn did(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let (error, drop) = (text(event, "error"), text(event, "drop"));
        let n = event["n"].as_u64();
        let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n) else {
            return;
        };
        let receipt = self.handed[index].receipt;
        if error.is_empty() && drop.is_empty() && !receipt.is_command() {
            if receipt == Receipt::Prompt {
                self.handed[index].receipt =
                    Receipt::Accepted(Instant::now() + PROMPT_RECEIPT_LIMIT);
            }
            return;
        }
        let Some(handed) = self.handed.remove(index) else {
            return;
        };
        if receipt == Receipt::Prompt && STOPPED.contains(&drop) {
            chat.queue.take_back(&handed.queued);
            chat.queue.rests = true;
        } else if receipt.is_command() && drop.is_empty() {
            self.ran_command(chat, &handed.queued, at);
            if !error.is_empty() {
                chat.push(at, failed_note(own_words(error), ""));
            }
        } else {
            let reason = if drop.is_empty() { error } else { drop };
            chat.queue.give_back(&handed.queued, own_words(reason));
        }
    }

    pub(super) fn ran_command(&mut self, chat: &mut Chat, queued: &str, at: u64) {
        self.end_writing(chat);
        self.renaming = false;
        // Nothing says how Claude calls the command, so after a new start it counts as the owner's.
        chat.ran(queued, at);
    }
}

/// Whether a person can have written this. Claude Code gives its own words the same place.
pub(crate) fn is_prompt(text: &str) -> bool {
    let text = text.trim_start();
    if text.is_empty() || text.starts_with("[Request interrupted") {
        return false;
    }
    let Some(rest) = text.strip_prefix('<') else {
        return true;
    };
    let name = rest
        .split(|c: char| c == '>' || c.is_ascii_whitespace())
        .next()
        .unwrap_or_default();
    !name.starts_with("local-command")
        && !matches!(
            name,
            "command-name"
                | "command-message"
                | "command-args"
                | "bash-input"
                | "bash-stdout"
                | "bash-stderr"
                | "task-notification"
                | "teammate-message"
                | "system-reminder"
                | "ide_opened_file"
                | "ide_selection"
        )
}
