use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use crate::{Error, socket::Connection};

const CALL_LIMIT: Duration = Duration::from_secs(10);
/// Chromium takes each message at once, so one that leaves this many waiting hangs.
const OUTGOING: usize = 4096;
/// Agents wait for room without blocking people.
const OF_AGENTS: usize = 256;
const MOST_HEARD: usize = 4096;

#[derive(Debug)]
pub(crate) struct Event {
    pub session: Option<String>,
    pub method: String,
    pub params: Value,
}

type Replies = HashMap<u64, oneshot::Sender<Result<Value, Error>>>;
/// Nothing once the browser ended, so that nobody waits for an answer then.
type Pending = Arc<Mutex<Option<Replies>>>;
/// The sessions of the agents, each with the queue of the agent that hears it.
type Agents = Arc<Mutex<HashMap<String, mpsc::Sender<String>>>>;

pub(crate) struct Answer {
    pending: Pending,
    id: u64,
    result: oneshot::Receiver<Result<Value, Error>>,
}

impl Answer {
    pub(crate) async fn wait(mut self) -> Result<Value, Error> {
        (&mut self.result).await.map_err(|_| Error::Stopped)?
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        take(&self.pending, self.id);
    }
}

#[derive(Clone)]
pub(crate) struct Devtools {
    outgoing: mpsc::Sender<String>,
    of_agents: mpsc::Sender<String>,
    pending: Pending,
    agents: Agents,
    next: Arc<AtomicU64>,
    kill: Arc<Notify>,
}

/// A session of the browser for one agent. Its commands, their numbers and its events stay apart from Kodosi's own
/// and from those of other agents, as on a connection of its own.
pub(crate) struct Session {
    devtools: Devtools,
    id: String,
    heard: mpsc::Receiver<String>,
}

#[derive(Deserialize)]
struct Head<'a> {
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(rename = "sessionId", borrow)]
    session: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct Reply {
    id: Option<u64>,
    result: Option<Value>,
    error: Option<ReplyError>,
    method: Option<String>,
    params: Option<Value>,
    #[serde(rename = "sessionId")]
    session: Option<String>,
}

#[derive(Deserialize)]
struct ReplyError {
    code: Option<i64>,
    message: String,
}

impl Devtools {
    /// `kill` ends a browser that takes no messages.
    pub(crate) fn over(
        socket: Connection,
        kill: Arc<Notify>,
    ) -> (Self, mpsc::UnboundedReceiver<Event>) {
        let (mut sink, mut source) = socket.split();
        let (outgoing, mut own) = mpsc::channel::<String>(OUTGOING);
        let (of_agents, mut theirs) = mpsc::channel::<String>(OF_AGENTS);
        let (events_in, events) = mpsc::unbounded_channel();
        let devtools = Self::new(outgoing, of_agents, kill);
        tokio::spawn(async move {
            loop {
                let message = tokio::select! {
                    biased;
                    Some(message) = own.recv() => message,
                    Some(message) = theirs.recv() => message,
                    else => return,
                };
                if sink.send(Message::text(message)).await.is_err() {
                    return;
                }
            }
        });
        let (replies, agents) = (Arc::clone(&devtools.pending), Arc::clone(&devtools.agents));
        tokio::spawn(async move {
            while let Some(Ok(message)) = source.next().await {
                let Message::Text(text) = message else {
                    continue;
                };
                if told(&agents, &text) {
                    continue;
                }
                let Ok(reply) = serde_json::from_str::<Reply>(&text) else {
                    continue;
                };
                if !answer(&replies, reply.id, reply.result, reply.error)
                    && let Some(method) = reply.method
                    && events_in
                        .send(Event {
                            session: reply.session,
                            method,
                            params: reply.params.unwrap_or_default(),
                        })
                        .is_err()
                {
                    break;
                }
            }
            agents
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            drop(
                replies
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take(),
            );
        });
        (devtools, events)
    }

    fn new(
        outgoing: mpsc::Sender<String>,
        of_agents: mpsc::Sender<String>,
        kill: Arc<Notify>,
    ) -> Self {
        Self {
            outgoing,
            of_agents,
            pending: Arc::new(Mutex::new(Some(Replies::new()))),
            agents: Agents::default(),
            next: Arc::new(AtomicU64::new(1)),
            kill,
        }
    }

    pub(crate) async fn session(&self) -> Result<Session, Error> {
        let answer = self
            .call("Target.attachToBrowserTarget", Value::default(), None)
            .await?;
        let id = answer["sessionId"].as_str().ok_or(Error::Malformed)?;
        let (hears, heard) = mpsc::channel(MOST_HEARD);
        self.agents().insert(id.to_owned(), hears);
        Ok(Session {
            devtools: self.clone(),
            id: id.to_owned(),
            heard,
        })
    }

    fn agents(&self) -> std::sync::MutexGuard<'_, HashMap<String, mpsc::Sender<String>>> {
        self.agents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn idle() -> (Self, mpsc::Receiver<String>) {
        let (outgoing, messages) = mpsc::channel(OUTGOING);
        (
            Self::new(outgoing.clone(), outgoing, Arc::default()),
            messages,
        )
    }

    pub(crate) async fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, Error> {
        let answer = self.request(method, &params, session);
        tokio::time::timeout(CALL_LIMIT, answer.wait())
            .await
            .map_err(|_| Error::Engine(format!("{method} did not answer")))?
    }

    pub(crate) fn send(&self, method: &str, params: &impl Serialize, session: Option<&str>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.write(id, method, params, session);
    }

    pub(crate) fn request(
        &self,
        method: &str,
        params: &impl Serialize,
        session: Option<&str>,
    ) -> Answer {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = oneshot::channel();
        if let Some(replies) = &mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner) {
            replies.insert(id, reply);
        }
        self.write(id, method, params, session);
        Answer {
            pending: Arc::clone(&self.pending),
            id,
            result,
        }
    }

    fn write(&self, id: u64, method: &str, params: &impl Serialize, session: Option<&str>) {
        #[derive(Serialize)]
        struct Command<'a, P> {
            id: u64,
            method: &'a str,
            params: &'a P,
            #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
            session: Option<&'a str>,
        }

        let command = serde_json::to_string(&Command {
            id,
            method,
            params,
            session,
        });
        if let Ok(command) = command
            && let Err(mpsc::error::TrySendError::Full(_)) = self.outgoing.try_send(command)
        {
            tracing::warn!("the browser takes no messages, so it is killed");
            self.kill.notify_one();
        }
    }
}

impl Session {
    /// `command` is a JSON object. One without a session is for the browser, which is this session.
    pub(crate) async fn send(&self, command: &str) -> bool {
        let own =
            serde_json::from_str::<Head<'_>>(command).is_ok_and(|head| head.session.is_none());
        let command = match command.trim_start().strip_prefix('{') {
            Some(fields) if own => format!(r#"{{"sessionId":"{}",{fields}"#, self.id),
            _ => command.to_owned(),
        };
        self.devtools.of_agents.send(command).await.is_ok()
    }

    pub(crate) async fn next(&mut self) -> Option<String> {
        let message = self.heard.recv().await?;
        let own = format!(r#","sessionId":"{}"}}"#, self.id);
        Some(match message.strip_suffix(&own) {
            Some(rest) => format!("{rest}}}"),
            None => message,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.heard.close();
        self.devtools.agents().retain(|_, hears| !hears.is_closed());
        // The browser ends the sessions that this one started with it.
        let params = serde_json::json!({ "sessionId": self.id });
        self.devtools.send("Target.detachFromTarget", &params, None);
    }
}

/// Passes a message on to the agent whose session it names. False when it is for Kodosi.
fn told(agents: &Agents, text: &str) -> bool {
    let Ok(head) = serde_json::from_str::<Head<'_>>(text) else {
        return false;
    };
    let mut agents = agents.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(hears) = head
        .session
        .and_then(|session| agents.get(&*session))
        .cloned()
    else {
        return false;
    };
    let child = |text: &str| {
        let event = serde_json::from_str::<Value>(text).ok()?;
        Some(event["params"]["sessionId"].as_str()?.to_owned())
    };
    match head.method.as_deref() {
        Some("Target.attachedToTarget") => {
            agents.extend(child(text).map(|child| (child, hears.clone())));
        }
        Some("Target.detachedFromTarget") => {
            child(text).map(|child| agents.remove(&child));
        }
        _ => {}
    }
    // Disconnect an agent that stops reading to keep the browser responsive.
    if hears.try_send(text.to_owned()).is_err() {
        agents.retain(|_, other| !other.same_channel(&hears));
    }
    true
}

fn take(replies: &Pending, id: u64) -> Option<oneshot::Sender<Result<Value, Error>>> {
    let mut replies = replies.lock().unwrap_or_else(PoisonError::into_inner);
    replies.as_mut()?.remove(&id)
}

fn answer(
    replies: &Pending,
    id: Option<u64>,
    result: Option<Value>,
    error: Option<ReplyError>,
) -> bool {
    let Some(id) = id else {
        return false;
    };
    if let Some(waiter) = take(replies, id) {
        let outcome = match error {
            Some(error) if error.code == Some(-32602) => {
                Err(Error::InvalidParameters(error.message))
            }
            Some(error) => Err(Error::Engine(error.message)),
            None => Ok(result.unwrap_or_default()),
        };
        drop(waiter.send(outcome));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn an_agent_hears_only_its_own_sessions_and_numbers_its_commands_itself() {
        let (devtools, mut messages) = Devtools::idle();
        let opening = tokio::spawn({
            let devtools = devtools.clone();
            async move { devtools.session().await }
        });
        let asked: Value = serde_json::from_str(&messages.recv().await.unwrap()).unwrap();
        assert_eq!(asked["method"], "Target.attachToBrowserTarget");
        let given = json!({"sessionId": "agent"});
        assert!(answer(
            &devtools.pending,
            asked["id"].as_u64(),
            Some(given),
            None
        ));
        let mut agent = opening.await.unwrap().unwrap();

        assert!(agent.send(r#"{"id":1,"method":"Target.getTargets"}"#).await);
        assert!(
            agent
                .send(r#"{"id":2,"method":"Page.enable","sessionId":"page"}"#)
                .await
        );
        for session in ["agent", "page"] {
            let sent: Value = serde_json::from_str(&messages.recv().await.unwrap()).unwrap();
            assert_eq!(sent["sessionId"], session);
        }

        let own = |text: &str| !told(&devtools.agents, text);
        assert!(own(r#"{"id":1,"result":{}}"#));
        assert!(own(
            r#"{"method":"Page.loadEventFired","params":{},"sessionId":"page"}"#
        ));
        assert!(!own(r#"{"id":1,"result":{},"sessionId":"agent"}"#));
        assert!(!own(
            r#"{"method":"Target.attachedToTarget","params":{"sessionId":"page"},"sessionId":"agent"}"#
        ));
        assert!(!own(r#"{"id":2,"result":{},"sessionId":"page"}"#));
        assert_eq!(agent.next().await.unwrap(), r#"{"id":1,"result":{}}"#);
        assert!(!agent.next().await.unwrap().contains("agent"));
        assert_eq!(
            agent.next().await.unwrap(),
            r#"{"id":2,"result":{},"sessionId":"page"}"#
        );

        drop(agent);
        assert!(devtools.agents().is_empty());
        let left: Value = serde_json::from_str(&messages.recv().await.unwrap()).unwrap();
        assert_eq!(
            (
                left["method"].as_str(),
                left["params"]["sessionId"].as_str()
            ),
            (Some("Target.detachFromTarget"), Some("agent"))
        );
    }
}
