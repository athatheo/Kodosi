//! Messages for an agent from outside its chat, such as Notes or the canvas. The runtime opens
//! chat like an app and closes it again.

use serde::{Deserialize, de::IgnoredAny};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout, timeout_at},
};
use uuid::Uuid;

use super::super::Runtime;
use crate::{
    Command, Error, Result,
    agents::{Agent, Spoken},
    chat::{ChatRequest, Frame},
    files::Attached,
    network::WAY,
    pipe::{CHAT_PIPE, PipeEnds},
    protocol::message_wait,
    terminal::Answer,
    text::Text,
};

pub(in crate::runtime) struct Prompt {
    /// The same words under the same name arrive once.
    pub(in crate::runtime) id: String,
    /// The conversation that they are for.
    pub(in crate::runtime) destination: String,
    pub(in crate::runtime) agent: Agent,
    pub(in crate::runtime) text: String,
    pub(in crate::runtime) attached: Attached,
    /// Somebody waits for the answer.
    pub(in crate::runtime) waits: bool,
}

/// Why an agent does not have the words.
pub(in crate::runtime) enum Missed {
    /// It does not take them.
    Refused(Text),
    /// The connection went before they were out.
    Unsent,
    /// Nobody knows whether they arrived.
    Unconfirmed,
}

impl From<Missed> for Error {
    fn from(missed: Missed) -> Self {
        match missed {
            Missed::Refused(why) => Self::Refused(why),
            Missed::Unsent => away(),
            Missed::Unconfirmed => Self::Text(text!(
                "Kodosi does not know whether the message arrived. Look at the chat before you send it again."
            )),
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn prompt_chat(
        &mut self,
        command: &Command,
        agent: Agent,
        text: String,
        pictures: Vec<String>,
    ) -> Result<()> {
        let session = self.command_session(command)?;
        self.job_capacity()?;
        let opening = self.open_chat(session)?;
        let loading = Attached::load(pictures, Vec::new());
        let until = Instant::now() + WAY;
        let giving = async move {
            let attached = loading.await.map_err(Error::before_send)?;
            let (mut chat, destination) = linked(opening, agent, until).await?;
            let prompt = Prompt {
                id: Uuid::now_v7().to_string(),
                destination,
                agent,
                text,
                attached,
                waits: false,
            };
            Ok(give(&mut chat, &prompt).await?)
        };
        self.spawn_for(command, giving, |runtime, command, ()| {
            runtime.result(command);
            Ok(())
        });
        Ok(())
    }

    pub(in crate::runtime) fn open_chat(&self, session: Uuid) -> Result<Answer<PipeEnds>> {
        let (pipe, view) = (Uuid::now_v7(), Uuid::now_v7());
        let chat = self.canvas_target(session)?;
        Ok(chat.open(pipe, view, CHAT_PIPE.to_owned(), self.shown_name()))
    }
}

/// The chat of a session as soon as it is linked to this agent, and the conversation that it shows then.
pub(in crate::runtime) async fn linked(
    opening: Answer<PipeEnds>,
    agent: Agent,
    until: Instant,
) -> Result<(PipeEnds, String)> {
    let linking = async {
        let mut chat = opening.await?;
        let shown = conversation_with(agent, &mut chat.receiver).await;
        shown.map(|shown| (chat, shown)).ok_or_else(away)
    };
    timeout_at(until, linking).await.map_err(|_| away())?
}

/// Hands the words to the agent, and waits until its chat has them.
pub(in crate::runtime) async fn give(
    chat: &mut PipeEnds,
    prompt: &Prompt,
) -> std::result::Result<(), Missed> {
    let frame = ChatRequest::message_frame(
        prompt.destination.clone(),
        prompt.id.clone(),
        prompt.text.clone(),
        Some(prompt.agent),
        prompt.waits,
        false,
        &prompt.attached,
    );
    let wait = message_wait(frame.len());
    let sent = chat.sender.send(frame).await;
    sent.map_err(|_| Missed::Unsent)?;
    let sent = heard(&mut chat.receiver, |frame| match frame {
        Frame::Sent { id, refusal } if id == prompt.id => Some(refusal),
        _ => None,
    });
    match timeout(wait, sent).await.ok().flatten() {
        Some(None) => Ok(()),
        Some(Some(refusal)) => Err(Missed::Refused(refusal)),
        None => Err(Missed::Unconfirmed),
    }
}

/// Waits for what the agent says to words that its chat has, and for the keys of the files that it showed for
/// that. Nothing comes when the connection went.
pub(in crate::runtime) async fn answer(
    chat: &mut PipeEnds,
    prompt: &str,
) -> Option<(Spoken, Vec<String>)> {
    let id = prompt.to_owned();
    ask_about(chat, prompt, ChatRequest::AwaitAnswer { id }).await
}

/// Tells the chat that nobody waits for an answer to these words any more, and waits until it knows that. Nothing
/// comes when the connection went before.
pub(in crate::runtime) async fn let_go(chat: &mut PipeEnds, prompt: &str) -> Option<()> {
    let id = prompt.to_owned();
    let told = ask_about(chat, prompt, ChatRequest::LetGo { id }).await;
    told.map(drop)
}

async fn ask_about(
    chat: &mut PipeEnds,
    prompt: &str,
    request: ChatRequest,
) -> Option<(Spoken, Vec<String>)> {
    let request = serde_json::to_vec(&request).ok()?;
    chat.sender.send(request).await.ok()?;
    heard(&mut chat.receiver, |frame| match frame {
        Frame::Answered {
            id,
            text,
            shown,
            failure,
        } if id == prompt => Some((failure.map_or(Ok(text), Err), shown)),
        _ => None,
    })
    .await
}

fn away() -> Error {
    Error::Refused(text!(
        "The agent takes no messages now. Send it again once it is back."
    ))
}

async fn heard<T>(
    frames: &mut mpsc::Receiver<Vec<u8>>,
    mut tells: impl FnMut(Frame<IgnoredAny, IgnoredAny>) -> Option<T>,
) -> Option<T> {
    loop {
        let frame = frames.recv().await?;
        if let Some(told) = serde_json::from_slice(&frame).ok().and_then(&mut tells) {
            return Some(told);
        }
    }
}

/// The conversation that a chat shows as soon as it is linked to this agent.
async fn conversation_with(agent: Agent, frames: &mut mpsc::Receiver<Vec<u8>>) -> Option<String> {
    #[derive(Deserialize)]
    struct Facts {
        agent: Option<String>,
    }
    #[derive(Deserialize)]
    struct Snapshot {
        destination: String,
        facts: Facts,
    }
    #[derive(Deserialize)]
    struct Update {
        changes: Vec<Change>,
    }
    #[derive(Deserialize)]
    struct Change {
        destination: Option<String>,
        facts: Option<Facts>,
    }
    let (mut there, mut place) = (None, String::new());
    loop {
        let frame = frames.recv().await?;
        match serde_json::from_slice::<Frame<Snapshot, Update>>(&frame) {
            Ok(Frame::Snapshot(snapshot)) => {
                (there, place) = (snapshot.facts.agent, snapshot.destination);
            }
            Ok(Frame::Update(update)) => {
                for change in update.changes {
                    if let Some(facts) = change.facts {
                        there = facts.agent;
                    }
                    if let Some(destination) = change.destination {
                        place = destination;
                    }
                }
            }
            _ => {}
        }
        if there.as_deref() == Some(agent.name()) {
            return Some(place);
        }
    }
}
