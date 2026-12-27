//! The messages of people to Copilot, and what became of them.

use serde_json::{Value, json};

use super::Copilot;
use crate::{
    chat::{
        host::{
            agents::bodies::{answer, failed_note, own_words},
            command::slash,
            json::{list, text, words},
            mention::pictured,
            pictures,
            state::Chat,
        },
        items::ChatGiven,
    },
    text::{Text, without_escapes},
};

const MOST_CHANGES: usize = 16;

/// The message that went to Copilot last, until its conversation has it.
pub(super) struct Handed {
    n: u64,
    queued: String,
    text: String,
    into_turn: bool,
    expects_echo: bool,
    pub(super) uncertain: bool,
}

impl Copilot {
    /// The next message for Copilot, when it can take one now.
    pub(super) fn hand_over(&mut self, chat: &mut Chat) -> Option<Value> {
        if self.restoring
            || self.stopping
            || self.compacting.is_some()
            || chat.queue.any_out()
            || !chat.asks.is_empty()
        {
            return None;
        }
        let into_turn = self.turn.is_some();
        let next = chat.queue.next(into_turn)?;
        let command = slash(&next.said).filter(|_| !next.literal);
        if let Some(turn) = &self.turn
            && (turn.stopped || turn.refuses_messages || command.is_some())
        {
            return None;
        }
        self.sent += 1;
        // `/plan` is a message in another mode, and every other command runs.
        let plan = command.and_then(|(name, words)| (name == "plan").then_some(words));
        let runs = command.is_some() && plan.is_none();
        let text = plan.unwrap_or(&next.said);
        let mut command = if runs {
            json!({"do": "command", "n": self.sent, "text": text.trim()})
        } else {
            json!({"do": "prompt", "n": self.sent, "text": text})
        };
        if !runs && !next.pictured.is_empty() {
            command["pictures"] = json!(next.pictured);
        }
        if plan.is_some() {
            command["mode"] = "plan".into();
        }
        if into_turn {
            command["steer"] = true.into();
        }
        let handed = Handed {
            n: self.sent,
            queued: next.shown.id.clone(),
            text: text.to_owned(),
            into_turn,
            // A native command can complete without producing a user.message event.
            expects_echo: !runs && (!text.is_empty() || !next.pictured.is_empty()),
            uncertain: false,
        };
        chat.queue.goes_out(&handed.queued);
        if !into_turn && handed.expects_echo {
            chat.give(&handed.queued, ChatGiven::Turn);
        }
        self.handed = Some(handed);
        Some(command)
    }

    pub(super) fn stop_turn(&mut self, chat: &mut Chat) -> Option<Value> {
        let works = self.turn.is_some() || self.compacting.is_some();
        if chat.refuse_asks() || self.stopping || !works {
            return None;
        }
        self.stopping = true;
        if let Some(turn) = &mut self.turn {
            turn.stopped = true;
        }
        let back = self.handed.iter().filter(|handed| handed.into_turn);
        let back = back.map(|handed| handed.n).collect::<Vec<_>>();
        Some(json!({"do": "stop", "back": back}))
    }

    pub(super) fn change_to(&mut self, line: &str) -> Option<Value> {
        let mut words = line.split_whitespace();
        let runs = match words.next() {
            Some("/rename") => true,
            Some("/model") => words.any(|word| word.starts_with("--")),
            _ => false,
        };
        if self.restoring || !runs {
            return None;
        }
        self.sent += 1;
        self.changes.push_back(self.sent);
        if self.changes.len() > MOST_CHANGES {
            self.changes.pop_front();
        }
        Some(json!({"do": "change", "n": self.sent, "text": line}))
    }

    /// A history event can be redelivered after the extension hands over to live input. Identical words with a
    /// fresh ID are new.
    pub(super) fn said_by_person(&mut self, chat: &mut Chat, id: &str, data: &Value, at: u64) {
        if self.people.knows(id) {
            return;
        }
        self.turn(at);
        let said = text(data, "content");
        let pictures = list(data, "attachments")
            .filter(|attached| is_picture(attached))
            .map(pictures::sent)
            .collect::<Vec<_>>();
        if said.is_empty() && pictures.is_empty() {
            return;
        }
        let handed = self.handed.take_if(|handed| handed.text == said);
        let queued = handed.map(|handed| handed.queued);
        let row = chat.said(id, queued, at, |by| pictured(said, by, pictures));
        self.people.remember(chat, id, row);
    }

    pub(super) fn did(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let n = event["n"].as_u64();
        let error = if event["timedOut"] == true {
            Some(text!(
                "The request timed out. Kodosi did not send it again."
            ))
        } else {
            words(event, "error").map(|words| own_words(&words))
        };
        if event["stop"] == true {
            self.stopping = false;
            if let Some(handed) = &mut self.handed {
                handed.uncertain |= error.is_some();
            }
            if let Some(turn) = &mut self.turn {
                if error.is_some() {
                    turn.stopped = false;
                }
            } else {
                if error.is_none() {
                    self.compacting = None;
                }
                self.retire_handed(chat);
            }
        } else if let Some(change) = self.changes.iter().position(|change| Some(*change) == n) {
            self.changes.remove(change);
        } else if n.is_some() {
            self.sent_message(chat, n, error, event, at);
            return;
        }
        if let Some(error) = error {
            chat.push(at, failed_note(error, ""));
        }
    }

    fn sent_message(
        &mut self,
        chat: &mut Chat,
        n: Option<u64>,
        error: Option<Text>,
        event: &Value,
        at: u64,
    ) {
        let Some(handed) = self.handed.take_if(|handed| Some(handed.n) == n) else {
            return;
        };
        if let Some(error) = error {
            if handed.into_turn {
                if let Some(turn) = &mut self.turn {
                    turn.refuses_messages = true;
                }
                chat.queue.take_back(&handed.queued);
            } else {
                chat.queue.refuse(&handed.queued, error);
            }
        } else if event["back"] == true {
            chat.queue.take_back(&handed.queued);
        } else if event["terminal"] == true {
            chat.queue.take_back(&handed.queued);
            chat.queue.in_terminal(&handed.queued);
        } else if let Some(said) = event["said"].as_str() {
            chat.ran(&handed.queued, at);
            let said = without_escapes(said);
            if !said.trim().is_empty() {
                chat.push(at, answer(&said, false));
            }
        } else if !handed.expects_echo && handed.text.is_empty() {
            // It planned nothing yet, and says so only by its mode.
            chat.ran(&handed.queued, at);
        } else if !handed.expects_echo {
            chat.queue.remove(&handed.queued);
        } else {
            if handed.into_turn {
                chat.give(&handed.queued, ChatGiven::Step);
            }
            self.handed = Some(handed);
        }
    }

    pub(super) fn retire_handed(&mut self, chat: &mut Chat) {
        if let Some(handed) = self.handed.take() {
            if handed.uncertain {
                chat.queue.unconfirm(&handed.queued);
            } else {
                chat.queue.remove(&handed.queued);
            }
        }
    }
}

fn is_picture(attached: &Value) -> bool {
    let path = text(attached, "path").to_ascii_lowercase();
    attached.get(pictures::KEY).is_some()
        || text(attached, "type") == "file"
            && [".png", ".jpg", ".jpeg", ".gif", ".webp"]
                .iter()
                .any(|kind| path.ends_with(kind))
}
