//! The chat of Codex.

mod asks;
mod commands;
mod facts;
mod helpers;
mod history;
mod items;
mod messages;
mod threads;
mod tools;
mod turn;

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::{
    Adapter, Route,
    bodies::{failed_note, own_words, tasks},
    calls::{Calls, outcome},
    items::Items,
};
use crate::{
    agents::{Agent, AgentSettings},
    chat::{
        facts::{ChatFacts, ChatNow},
        host::{
            json::{list, number, text, words},
            state::{Chat, Doing},
        },
        items::ChatBody,
    },
};

use commands::{Input, offer_commands};
use facts::{limits, permissions, settings, used};
use helpers::Child;
use messages::Handed;
use threads::{Follows, Startup};
use turn::{Pause, Turn};

pub(crate) use items::message_visible;
pub(crate) use tools::plain;
pub(in crate::chat::host) use tools::{has_pictures, take_pictures};

pub(in crate::chat::host) const DELEGATION: &str = "collabAgentToolCall";
const IMPLEMENT: &str = "Implement the plan.";

#[derive(Default)]
pub(super) struct Codex {
    calls: Calls<Self>,
    thread: Option<String>,
    previous_thread: Option<String>,
    startup: Startup,
    follows: Follows,
    passed: VecDeque<String>,
    observed: u64,
    selected: Option<u64>,
    turn: Option<Turn>,
    last_ended: Option<String>,
    reverted_turns: VecDeque<String>,
    items: Items,
    summary_part: Option<(String, u64)>,
    children: VecDeque<(String, Child)>,
    handed: Option<Handed>,
    command_tail: Option<String>,
    default_mode: Option<(String, Option<String>)>,
    plan_mode: Option<Value>,
    loading_modes: bool,
    plan: Option<String>,
    /// The terminal shows the question about its plan too.
    asks_there: bool,
    now: Option<ChatNow>,
}

impl Codex {
    fn hello(&mut self, chat: &mut Chat) {
        *self = Self {
            loading_modes: true,
            previous_thread: self.thread.take().or_else(|| self.previous_thread.take()),
            ..Self::default()
        };
        // Codex usually still has the same thread open. Another one brings its own key.
        let facts = ChatFacts::of(Agent::Codex, self.previous_thread.as_deref());
        chat.greeted(true, facts);
        offer_commands(chat);
        self.calls
            .ask("collaborationMode/list", json!({}), |codex, _, _, modes| {
                let mut modes = modes.into_iter().flat_map(|modes| list(modes, "data"));
                codex.plan_mode = modes.find(|mask| text(mask, "mode") == "plan").cloned();
                codex.loading_modes = false;
            });
        self.calls.ask(
            "account/rateLimits/read",
            Value::Null,
            |_, chat, _, read| {
                if let Ok(read) = read {
                    limits(chat, read);
                }
            },
        );
        self.calls
            .ask("thread/loaded/list", json!({}), |codex, _, _, loaded| {
                if let Ok(loaded) = loaded {
                    codex.find_conversation(loaded);
                }
            });
    }

    /// News of the server. It tells of every conversation that is open in this Codex.
    fn note(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let params = &event["p"];
        match text(event, "m") {
            "thread/started" => {
                if let Some(thread) = params.get("thread") {
                    self.observed += 1;
                    self.consider(chat, thread, self.observed);
                }
            }
            "account/rateLimits/updated" => limits(chat, params),
            news if self.is_ours(params) => self.heard(chat, news, params, at),
            // The person may have gone on in that one.
            "thread/status/changed" if text(&params["status"], "type") == "active" => {
                self.look(text(params, "threadId"));
            }
            "thread/goal/cleared" => self.look(text(params, "threadId")),
            _ => {}
        }
    }

    /// News of the conversation that the chat shows.
    fn heard(&mut self, chat: &mut Chat, news: &str, params: &Value, at: u64) {
        let turn = text(params, "turnId");
        let current = self.accepts_turn(turn);
        let item = &params["item"];
        match news {
            "thread/reverted" => self.reverted(chat, text(params, "threadId"), at),
            "thread/status/changed" => self.status_changed(text(&params["status"], "type")),
            "thread/tokenUsage/updated" => used(chat, &params["tokenUsage"]),
            "thread/settings/updated" => {
                settings(chat, &params["threadSettings"]);
                self.saw_settings(&params["threadSettings"]);
            }
            "turn/started" => self.turn_started(chat, &params["turn"]),
            "turn/completed" => self.turn_completed(chat, &params["turn"], at),
            "turn/plan/updated" if current => chat.tasks = tasks(list(params, "plan"), "step"),
            "item/started" | "item/completed" if text(item, "type") == "enteredReviewMode" => {
                self.enter_review(turn);
            }
            "item/started" | "item/completed" if text(item, "type") == "exitedReviewMode" => {
                self.leave_review(turn);
            }
            "item/started" if current => {
                self.works_in(words(params, "turnId"));
                self.item(chat, item, at, false);
            }
            "item/completed" if current || self.ends_later(chat, turn, item) => {
                self.item(chat, item, at, true);
            }
            "item/reasoning/summaryTextDelta" if current => self.summary_delta(chat, params, at),
            "item/fileChange/patchUpdated" if current => self.patched(chat, params, at),
            "item/mcpToolCall/progress" => {
                if let Some(id) = self.items.get(text(params, "itemId")) {
                    chat.mcp_progress(id, text(params, "message"));
                }
            }
            "item/agentMessage/delta" | "item/plan/delta" if current => {
                self.piece(chat, news, params, at);
            }
            "item/commandExecution/outputDelta" => self.piece(chat, news, params, at),
            "serverRequest/resolved" => self.resolved(chat, &params["requestId"]),
            _ => {}
        }
        if let Some(active) = &mut self.turn
            && (active.pause.is_some() || matches!(news, "error" | "item/started"))
            && active.includes(turn)
        {
            active.observe_pause(news, params);
        }
    }

    /// Whether something ends now that went on after its turn.
    fn ends_later(&self, chat: &Chat, turn: &str, item: &Value) -> bool {
        !self.reverted_turns.iter().any(|gone| gone == turn)
            && self.background_completion(chat, item)
    }
}

impl Adapter for Codex {
    fn kind(&self) -> Agent {
        Agent::Codex
    }

    fn runs(&self, facts: &ChatFacts) -> AgentSettings {
        AgentSettings {
            model: facts.model.clone(),
            effort: facts.effort.clone(),
            // Its line does not tell them once it came back to a conversation.
            permissions: permissions(facts.mode),
            ..AgentSettings::default()
        }
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) {
        let at = number(event, "t");
        match text(event, "k") {
            "hello" => self.hello(chat),
            "note" => self.note(chat, event, at),
            "request" => self.request(chat, event, at),
            "reply" => {
                if let Some(then) = self.calls.answered(event) {
                    then(self, chat, at, outcome(event));
                }
            }
            "end" => self.lost(chat),
            _ => {}
        }
    }

    fn lost(&mut self, chat: &mut Chat) {
        self.calls.clear();
        self.turn = None;
        self.now = None;
        self.plan = None;
        self.asks_there = false;
        self.handed = None;
        self.children.clear();
        chat.leave();
    }

    fn does(&self) -> Doing {
        let Some(turn) = &self.turn else {
            // The app-server connects before the CLI asks its startup questions.
            return if self.thread.is_some() {
                Doing::Rests
            } else {
                Doing::Away
            };
        };
        Doing::Works(match turn.pause {
            Some(Pause::Sleep(_)) => Some(ChatNow::Waiting),
            Some(Pause::Retry) => Some(ChatNow::Retrying),
            None => self.now.clone(),
        })
    }

    fn can_show_chat(&self) -> bool {
        self.thread.is_some()
    }

    fn conversation(&self) -> Option<&str> {
        self.thread.as_deref()
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, crate::text::Text> {
        Ok(match Input::parse(text, literal)? {
            Input::Message | Input::Plan(_) => Route::Message,
            Input::Call(..) => Route::Command,
            Input::Terminal => Route::Terminal,
        })
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        if let Some(thread) = self.thread.clone()
            && chat.asks.is_empty()
            && !chat.queue.any_out()
        {
            if self.turn.is_some() {
                self.steer(chat, &thread);
            } else {
                self.start(chat, &thread);
            }
        }
        self.calls.take()
    }

    fn leaves_question(&mut self, chat: &Chat) -> bool {
        chat.asks.is_empty() && std::mem::take(&mut self.asks_there)
    }

    fn change(&mut self, line: &str) -> Vec<Value> {
        if self.change_settings(line) {
            self.calls.take()
        } else {
            Vec::new()
        }
    }

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        let runs = |turn: &Turn| !turn.stopped && (turn.id.is_some() || turn.review);
        if !chat.refuse_asks() && self.turn.as_ref().is_some_and(runs) {
            self.interrupt();
        }
        None
    }
}

/// The words of Codex for something that it did not do.
fn refused(error: &Value) -> ChatBody {
    let error = words(error, "message").map(|words| own_words(&words));
    failed_note(error.unwrap_or_else(|| text!("That did not work.")), "")
}
