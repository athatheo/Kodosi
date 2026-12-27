//! Hold each outgoing message until the chat acknowledges it. Reuse its number on the next
//! connection to prevent duplicate delivery.

use std::collections::HashMap;

use aws_lc_rs::digest;
use tokio::time::{Duration, Instant};
use uuid::Uuid;

use super::{super::Runtime, Kept, Pipes, State};
use crate::{
    Command, Error, Result,
    chat::ChatRequest,
    files::Attached,
    hex::hex,
    ids::parse_id,
    pipe::CHAT_PIPE,
    protocol::{DraftPlace, message_wait},
    text::Text,
};

/// How long a message has, from each try on.
const PATIENCE: Duration = Duration::from_mins(1);

#[derive(Default)]
pub(super) struct Outbox {
    messages: Vec<Message>,
    /// The destination and the turn of a chat that has not named its conversation yet, by its pipe.
    turns: HashMap<Uuid, (String, Uuid)>,
}

struct Message {
    /// The request that hears how it ended.
    command: Command,
    number: String,
    pipe: Uuid,
    frame: Vec<u8>,
    /// The connection that it went out over, while that one is there.
    over: Option<Uuid>,
    /// It can have arrived.
    went: bool,
    until: Instant,
}

impl Message {
    fn wait(&mut self) {
        self.until = Instant::now() + message_wait(self.frame.len()).max(PATIENCE);
    }

    /// Goes out over the connection of its pipe, once over each one.
    fn follow(&mut self, kept: Option<&Kept>) {
        if let Some(over) = self.over
            && !kept.is_some_and(|kept| kept.carries(over))
        {
            self.over = None;
            self.wait();
        }
        if self.over.is_none()
            && let Some(State::Open {
                attempt, sender, ..
            }) = kept.map(|kept| &kept.state)
            && sender.try_send(self.frame.clone()).is_ok()
        {
            (self.over, self.went) = (Some(*attempt), true);
            self.wait();
        }
    }

    /// Why it goes no further.
    fn failure(&self) -> Error {
        if self.went {
            return Error::Text(text!(
                "Kodosi couldn’t confirm delivery. You can resend this message without creating a duplicate."
            ));
        }
        Error::Refused(text!("The message did not go out. Send it again."))
    }
}

impl Outbox {
    pub(super) fn due(&self) -> Option<Instant> {
        self.messages.iter().map(|message| message.until).min()
    }

    fn turn(&mut self, pipe: Uuid, destination: &str) -> Uuid {
        let begin = || (destination.to_owned(), Uuid::now_v7());
        let turn = self.turns.entry(pipe).or_insert_with(begin);
        if turn.0 != destination {
            *turn = begin();
        }
        turn.1
    }
}

impl Pipes {
    pub(super) fn is_chat(&self, pipe: Uuid) -> bool {
        self.open
            .get(&pipe)
            .is_some_and(|kept| kept.key == CHAT_PIPE)
    }

    /// Hands a chat a frame, and says over which connection it goes.
    pub(super) fn tell_chat(&self, pipe: Uuid, frame: Vec<u8>) -> Option<Uuid> {
        let kept = self.open.get(&pipe)?;
        let State::Open {
            sender, attempt, ..
        } = &kept.state
        else {
            return None;
        };
        (kept.key == CHAT_PIPE && sender.try_send(frame).is_ok()).then_some(*attempt)
    }

    /// Sends what waits, and takes out the messages that go no further.
    fn tend_outbox(&mut self) -> Vec<Message> {
        let now = Instant::now();
        let open = &self.open;
        self.outbox.turns.retain(|pipe, _| open.contains_key(pipe));
        for message in &mut self.outbox.messages {
            message.follow(open.get(&message.pipe));
        }
        let ended =
            |message: &mut Message| message.until <= now || !open.contains_key(&message.pipe);
        self.outbox.messages.extract_if(.., ended).collect()
    }
}

/// The same words and files in the same turn are the same message, wherever the chat has it now.
fn number(turn: Uuid, words: &str, literal: bool, attached: &Attached) -> String {
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut add = |part: &[u8]| {
        hash.update(&part.len().to_be_bytes());
        hash.update(part);
    };
    add(turn.as_bytes());
    add(words.as_bytes());
    add(&[literal.into()]);
    for picture in &attached.pictures {
        add(&picture.bytes);
    }
    for file in &attached.files {
        add(file.name.as_bytes());
        add(&file.bytes);
    }
    hex(hash.finish().as_ref())
}

impl Runtime {
    pub(in crate::runtime) fn send_to_chat(&mut self, command: &Command) -> Result<()> {
        let Command::ChatSend {
            pipe,
            destination,
            conversation,
            draft,
            pictures,
            files,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a chat message".to_owned()));
        };
        let pipe = parse_id(pipe)?;
        let session = self
            .pipes
            .session(pipe)
            .filter(|_| self.pipes.is_chat(pipe))
            .ok_or(Error::NotFound)?;
        self.job_capacity()?;
        let turn = match conversation {
            Some(conversation) => {
                let key = self.draft_key(&DraftPlace::chat(session, conversation))?;
                self.drafts.turn(key)
            }
            None => self.pipes.outbox.turn(pipe, destination),
        };
        let (destination, words) = (destination.clone(), draft.message());
        let literal = draft.literal && words.starts_with('/');
        let loading = Attached::load(pictures.clone(), files.clone());
        let reading = async move {
            let attached = loading.await?;
            let framing = tokio::task::spawn_blocking(move || {
                let number = number(turn, &words, literal, &attached);
                let id = number.clone();
                let frame = ChatRequest::message_frame(
                    destination,
                    id,
                    words,
                    None,
                    false,
                    literal,
                    &attached,
                );
                (number, frame)
            });
            let unread = |error| Error::Other(format!("The message was not read: {error}"));
            framing.await.map_err(unread)
        };
        let command = command.clone();
        self.spawn(reading, move |runtime, read, current| {
            match if current { read } else { Err(Error::Stale) } {
                Ok((number, frame)) => {
                    let mut message = Message {
                        command,
                        number,
                        pipe,
                        frame,
                        over: None,
                        went: false,
                        until: Instant::now(),
                    };
                    message.wait();
                    runtime.pipes.outbox.messages.push(message);
                    runtime.tend_outbox();
                }
                Err(error) => runtime.error(&command, &error.before_send()),
            }
        });
        Ok(())
    }

    pub(in crate::runtime) fn tend_outbox(&mut self) {
        for message in self.pipes.tend_outbox() {
            self.error(&message.command, &message.failure());
        }
    }

    /// The chat says that it has a message, or why not.
    pub(in crate::runtime) fn message_answered(
        &mut self,
        pipe: Uuid,
        number: &str,
        refusal: Option<Text>,
    ) {
        let messages = &mut self.pipes.outbox.messages;
        let answered = |message: &Message| message.pipe == pipe && message.number == number;
        let Some(at) = messages.iter().position(answered) else {
            return;
        };
        let command = messages.remove(at).command;
        match refusal {
            None => {
                self.message_arrived(pipe, &command);
                self.result(&command);
            }
            Some(refusal) => self.error(&command, &Error::Refused(refusal)),
        }
    }

    /// What arrived is not unsent any more, and the same words again are another message.
    fn message_arrived(&mut self, pipe: Uuid, command: &Command) {
        let Command::ChatSend {
            conversation,
            draft,
            ..
        } = command
        else {
            return;
        };
        self.pipes.outbox.turns.remove(&pipe);
        let session = self.pipes.session(pipe);
        if let Some((session, conversation)) = session.zip(conversation.as_deref())
            && let Ok(key) = self.draft_key(&DraftPlace::chat(session, conversation))
        {
            self.drafts.arrived(key, draft);
        }
    }
}
