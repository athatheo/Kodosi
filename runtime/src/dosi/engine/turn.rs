//! One turn of Dosi, from the message to its end.

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    BEAT, Engine, FLUSH_DELAY, Typing, expression, provider::Process, saved::TurnTime,
    writing::Writing,
};
use crate::{
    Error, Result,
    agents::Agent,
    dosi::{
        DosiAttachment, DosiBody, DosiItem, DosiTone, DosiVoice, attachments,
        conversation::{self, Conversation},
        live,
    },
    text::Text,
};

const SPOKEN_EFFORT: &str = "low";

const SPOKEN: &str = "(The user spoke to you, and a TTS model will speak your reply aloud. That \
    voice is your voice. Write the way people actually talk, not the way people write.\n\n\
    Spoken and written language are different: the user is listening once, often without looking \
    at a screen. Use natural conversational phrasing, contractions, and rhythm that sounds good \
    aloud. Avoid markdown, bullet lists, headings, code blocks, raw file paths, URLs, and symbols \
    that sound awkward when spoken. Explain what happened in plain speech instead of reciting raw \
    output, and keep it easy to follow by ear.\n\n\
    Speech recognition can mishear names or pick up the tail of your last reply from the mic; act \
    on the likely meaning without pointing out transcription errors. Anything you put in a code \
    block, table, or on your canvas isn't spoken, so give the answer aloud first and mention it's \
    there if they want to look. If a request needs deep work or longer reasoning, offer to hand \
    it off to a session or follow up in text.)";

const SIGN_IN: [&str; 8] = [
    "/login",
    "log in",
    "login",
    "sign in",
    "authenticat",
    "api key",
    "401",
    "unauthorized",
];

pub(super) fn effective_effort(configured: Option<String>, spoken: bool) -> Option<String> {
    if spoken && !matches!(configured.as_deref(), Some("none" | "minimal")) {
        Some(SPOKEN_EFFORT.to_owned())
    } else {
        configured
    }
}

/// The turn that runs here.
pub(super) struct Turn {
    /// What the person said, with what belongs to it.
    pub text: String,
    /// What waits for the provider to become ready.
    pub pending: Option<String>,
    pub writing: Writing,
    pub ran_tool: bool,
    pub stopping: bool,
    /// When the agent is ended, because it did not stop by itself.
    pub ends_at: Option<Instant>,
    /// When the other devices hear again that the turn runs.
    beat_at: Option<Instant>,
    /// Items with words that no app got yet, and when the apps get them.
    unshown: Vec<String>,
    shown_at: Option<Instant>,
    /// Kept for the turn so a device can miss a live update and still hear of a withdrawal.
    pub retracted: Vec<String>,
}

impl Turn {
    pub(super) fn due(&self) -> Option<Instant> {
        [self.ends_at, self.beat_at, self.shown_at]
            .into_iter()
            .flatten()
            .min()
    }

    /// The first public words go out in this tick. Partial text stays out of the log.
    pub(super) fn words(
        &mut self,
        chat: &mut Conversation,
        block: &str,
        text: &str,
        thought: bool,
        done: bool,
    ) -> Option<DosiItem> {
        let (id, first) = self.writing.words(chat, block, text, thought, done)?;
        if done {
            return chat.item(id).cloned();
        }
        if !self.unshown.iter().any(|known| known == id) {
            self.unshown.push(id.to_owned());
            if first && !thought {
                self.shown_at = Some(Instant::now());
            } else {
                self.shown_at
                    .get_or_insert_with(|| Instant::now() + FLUSH_DELAY);
            }
        }
        None
    }

    pub(super) fn retract(&mut self, chat: &mut Conversation, block: &str) -> bool {
        let Some(id) = self.writing.retract(chat, block) else {
            return false;
        };
        self.shown(&id);
        if self.retracted.len() == live::MAX_LIVE_ITEMS {
            self.retracted.remove(0);
        }
        self.retracted.push(id);
        true
    }

    /// The apps get the item now.
    pub(super) fn shown(&mut self, item: &str) {
        self.unshown.retain(|unshown| unshown != item);
        if self.unshown.is_empty() {
            self.shown_at = None;
        }
    }
}

/// The message whose files are looked at, and what came of it.
pub(super) struct Check {
    message: String,
    pub files: Option<Result<String>>,
}

impl Engine {
    /// Does what time brings, and begins the message that waits longest if nothing else runs.
    pub(crate) fn tick(&mut self, now: Instant) {
        let is_due = |at: &mut Instant| *at <= now;
        let (mut ends, mut beats) = (false, false);
        if let Some(turn) = &mut self.turn {
            ends = turn.ends_at.take_if(is_due).is_some();
            beats = turn.beat_at.take_if(is_due).is_some();
            if beats {
                turn.beat_at = Some(now + BEAT);
            }
            if turn.shown_at.take_if(is_due).is_some()
                && let Some(chat) = self.chat.conversation()
            {
                let items = turn.unshown.drain(..).filter_map(|id| chat.item(&id));
                let items = items.cloned().collect::<Vec<_>>();
                self.chat.out.items.extend(items);
            }
        }
        if beats {
            self.record_turn(true);
        }
        let process = self.process.as_ref();
        if ends && let Some(child) = process.and_then(Process::child) {
            child.end();
        }
        if let Some(process) = process
            && process.over_at().is_some_and(|at| at <= now)
        {
            let reason = self.turn.as_ref().map(|turn| {
                if turn.pending.is_none() {
                    return text!(
                        "Dosi lost contact with the agent. Check what ran before sending again."
                    )
                    .in_language(crate::text::language());
                }
                text!(
                    "{agent} did not start in time. Send your message again.",
                    agent = process.key.agent.label()
                )
                .in_language(crate::text::language())
            });
            self.finish(true, reason);
        }
        while self.is_free() && self.begin_next() {}
    }

    pub(super) fn is_free(&self) -> bool {
        self.turn.is_none() && !self.checks() && self.chat.remote().is_none() && self.chat.ready()
    }

    pub(super) fn checks(&self) -> bool {
        self.check
            .as_ref()
            .is_some_and(|check| check.files.is_none())
    }

    /// Says whether a message was taken. One that names files waits until they were looked at,
    /// because the person can take it back until then.
    fn begin_next(&mut self) -> bool {
        let queued = self.queue.front().filter(|_| self.chat.is_on()).cloned();
        let from_here = queued.is_some();
        let Some((message, context)) = queued.or_else(|| self.chat.asked_here()) else {
            return self.wake();
        };
        let Some(files) = self.checked(&message.id, &message.attachments) else {
            return false;
        };
        if from_here {
            self.queue.pop_front();
        } else {
            self.chat.opened(&message.id, None);
        }
        let off = text!(
            "Dosi is off on {computer}. Turn it on in Settings there.",
            computer = self.chat.computer()
        );
        match self.agent_here(off).and_then(|agent| Ok((agent, files?))) {
            Ok((agent, files)) => {
                let text = self.compose(&message.text, context, message.voice, files);
                let person = from_here.then_some(DosiBody::Person {
                    text: message.text,
                    from_note: None,
                    attachments: message.attachments,
                });
                self.begin(agent, Some(message.id), person, text, message.voice);
            }
            Err(error) if from_here => {
                let message = std::iter::once(message);
                self.chat.fail_queued(message, &error.text());
            }
            Err(error) => self.refuse(message.id, &error.text()),
        }
        true
    }

    /// Continues without a new message, after an answer of the person.
    fn wake(&mut self) -> bool {
        let Some(agent) = self.agent().filter(|_| self.chat.is_on() && self.wake) else {
            return false;
        };
        self.sync_local_files();
        self.wake = false;
        let notes = std::mem::take(&mut self.notes).join("\n\n");
        self.begin(agent, None, None, notes, None);
        true
    }

    /// What the agent hears of the files of a message, once they were looked at.
    fn checked(&mut self, message: &str, files: &[DosiAttachment]) -> Option<Result<String>> {
        if files.is_empty() {
            return Some(Ok(String::new()));
        }
        if let Some(check) = self.check.take().filter(|check| check.message == message) {
            return check.files;
        }
        self.check = Some(Check {
            message: message.to_owned(),
            files: None,
        });
        let (root, files) = (self.input_folder(), files.to_vec());
        let look = tokio::task::spawn_blocking(move || attachments::for_provider(&root, &files));
        let message = message.to_owned();
        self.jobs.start(look, move |engine: &mut Self, result| {
            // The person can have stopped the message meanwhile.
            let check = engine.check.as_mut().filter(|check| check.files.is_none());
            if let Some(check) = check.filter(|check| check.message == message) {
                check.files = Some(result.unwrap_or(Err(Error::Stopped)));
            }
        });
        None
    }

    fn compose(
        &mut self,
        text: &str,
        context: Option<String>,
        voice: Option<DosiVoice>,
        files: String,
    ) -> String {
        self.sync_local_files();
        self.wake = false;
        let mut parts = std::mem::take(&mut self.notes);
        parts.extend(context);
        if let Some(voice) = voice {
            parts.push(SPOKEN.to_owned());
            if voice == DosiVoice::Soniox {
                parts.push(expression::suggestions());
            }
        }
        if let Some(file) = &self.transcript {
            parts.push(format!(
                "(The meeting transcript is growing in \"{file}\" in your folder.)"
            ));
        }
        parts.extend([text.to_owned(), files]);
        parts.retain(|part| !part.is_empty());
        parts.join("\n\n")
    }

    /// Answers a request of another device with the reason why nothing runs.
    fn refuse(&mut self, turn: String, reason: &Text) {
        let notice = DosiItem::failure(&turn, reason);
        self.chat.current().place(notice.clone());
        self.chat.append_turn(&turn, true);
        self.chat.out.item(&notice);
        self.chat.write(notice);
        self.chat.append_turn(&turn, false);
        self.chat.out.snapshot = true;
    }

    fn begin(
        &mut self,
        agent: Agent,
        turn: Option<String>,
        person: Option<DosiBody>,
        text: String,
        voice: Option<DosiVoice>,
    ) {
        let at = crate::clock::now_signed_ms();
        let retired = self.retire_at(at);
        let conversation = self.chat.current();
        let id = conversation.id.clone();
        let turn = turn.unwrap_or_else(|| Uuid::now_v7().to_string());
        let mut items = conversation.close_questions(false);
        if retired && was_silent(conversation, &turn, at) {
            let notice = DosiBody::Notice {
                tone: DosiTone::Fresh,
                text: None,
            };
            items.push(conversation.push(Uuid::now_v7().to_string(), notice));
        }
        let writing = Writing::new(turn, voice);
        items.extend(person.map(|person| writing.push(conversation, person)));
        if retired {
            self.saved
                .conversations
                .retain(|saved| saved.conversation != id);
            self.save();
        }
        let shared = self.chat.book_user().is_some();
        let key = self.process_key(id, agent, voice.is_some());
        self.turn = Some(Turn {
            pending: None,
            text,
            writing,
            ran_tool: false,
            stopping: false,
            ends_at: None,
            beat_at: shared.then(|| Instant::now() + BEAT),
            unshown: Vec::new(),
            shown_at: None,
            retracted: Vec::new(),
        });
        // The message counts as taken before the agent can act on it.
        self.chat.keep_marks();
        self.record_turn(true);
        for item in items {
            self.chat.out.item(&item);
            self.chat.write(item);
        }
        self.chat.out.snapshot = true;
        self.tell_agent(key, Some(TurnTime::began(at)));
    }

    /// Tells the other devices that the turn runs, or that it is over.
    fn record_turn(&mut self, open: bool) {
        if let Some(turn) = &self.turn {
            let turn = turn.writing.turn().to_owned();
            self.chat.append_turn(&turn, open);
        }
    }

    /// Ends the turn, if one runs, and after a failure the agent too.
    pub(super) fn finish(&mut self, failed: bool, problem: Option<String>) {
        let agent = self.process.as_ref().map(|process| process.key.agent);
        if failed {
            self.process = None;
        }
        let Some(turn) = self.turn.take() else {
            return;
        };
        if let Some(id) = self.chat.conversation_id()
            && let Some(work) = self.saved.last_turn(id)
        {
            work.active = crate::clock::now_signed_ms();
            self.save();
        }
        let computer = self.chat.computer();
        let Some(conversation) = self.chat.conversation_mut() else {
            return;
        };
        let (id, stopped) = (turn.writing.turn().to_owned(), turn.stopping);
        let mut settled = turn.writing.settle(conversation, stopped);
        if stopped || failed {
            let notice = if stopped {
                DosiBody::Notice {
                    tone: DosiTone::Stopped,
                    text: None,
                }
            } else {
                failure(problem.as_deref(), agent, &computer)
            };
            settled.push(conversation.push(id.clone(), notice));
        }
        for item in settled {
            self.chat.out.item(&item);
            self.chat.write(item);
        }
        self.chat.append_turn(&id, false);
        self.chat.out.snapshot = true;
        self.sync_files(turn.ran_tool);
        self.process.take_if(|process| process.outdated);
        if let Some(process) = &mut self.process {
            process.rest();
        }
    }

    /// The person answered a question. The answer goes to the terminal that it is about, and to
    /// the agent with its next message or, if only the agent can go on from it, at once.
    pub(super) fn go_on(&mut self, answered: DosiItem) {
        if !self.chat.is_on() {
            return;
        }
        let DosiBody::Question {
            question,
            options,
            keys,
            terminal: session,
            answer: Some(choices),
            ..
        } = answered.body
        else {
            return;
        };
        let (picked, own): (Vec<_>, Vec<_>) = choices
            .into_iter()
            .partition(|choice| options.contains(choice));
        let with = if picked.is_empty() {
            String::new()
        } else {
            format!(" with {}", picked.join(", "))
        };
        let words = own.first().map_or_else(String::new, |own| {
            let and = if picked.is_empty() { "" } else { " and" };
            format!("{and} in their own words: \"{own}\"")
        });
        let note = format!("The person answered \"{question}\"{with}{words}");
        if let Some(session) = session {
            let typed = picked
                .iter()
                .map(|choice| {
                    let index = options.iter().position(|option| option == choice);
                    index.and_then(|index| keys.get(index)).unwrap_or(choice)
                })
                .collect::<Vec<_>>();
            for text in &typed {
                self.typing.push(Typing {
                    session: session.clone(),
                    text: format!("{text}\r"),
                });
            }
            let action = if typed.is_empty() {
                "Kodosi typed nothing".to_owned()
            } else {
                let keys = typed
                    .iter()
                    .map(|text| format!("\"{text}\" and Enter"))
                    .collect::<Vec<_>>()
                    .join(", then ");
                format!("Kodosi requested {keys} in the session {session}. Delivery is unconfirmed")
            };
            self.notes.push(format!("{note}. {action}."));
            if own.is_empty() {
                return;
            }
        } else {
            self.notes.push(format!("{note}."));
        }
        self.wake = true;
    }
}

/// Whether Dosi said nothing for so long before this turn that it should say that it starts anew.
fn was_silent(conversation: &Conversation, turn: &str, now: i64) -> bool {
    let is_new_start = |item: &DosiItem| {
        matches!(
            item.body,
            DosiBody::Notice {
                tone: DosiTone::Fresh,
                ..
            }
        )
    };
    conversation
        .items()
        .rfind(|item| {
            let said = !matches!(item.body, DosiBody::Person { .. } | DosiBody::Notice { .. });
            item.turn != turn && (said || is_new_start(item))
        })
        .is_some_and(|last| !is_new_start(last) && TurnTime::began(last.at).expired(now))
}

/// Says what went wrong, and where to sign in if that is the problem.
fn failure(problem: Option<&str>, agent: Option<Agent>, computer: &str) -> DosiBody {
    let problem = problem.map(|problem| conversation::clip(problem.trim(), 2000));
    let lower = problem.as_deref().map(str::to_ascii_lowercase);
    let signs_in = lower.is_some_and(|lower| SIGN_IN.iter().any(|word| lower.contains(word)));
    if !signs_in {
        return DosiBody::Notice {
            tone: DosiTone::Failed,
            text: problem,
        };
    }
    let place = agent.map(|agent| match computer {
        "" => format!("{}\n", agent.label()),
        computer => format!("{} · {computer}\n", agent.label()),
    });
    DosiBody::Notice {
        tone: DosiTone::SignIn,
        text: problem.map(|problem| place.unwrap_or_default() + &problem),
    }
}
