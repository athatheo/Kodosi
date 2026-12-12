use std::{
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
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use crate::Error;

const CALL_LIMIT: Duration = Duration::from_secs(10);
const OUTGOING: usize = 1024;

#[derive(Debug)]
pub(crate) struct Event {
    pub session: Option<String>,
    pub method: String,
    pub params: Value,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, Error>>>>>;

// A resize may stop waiting for a mouse event, or the caller may cancel
// a page command. Neither case should leave a sender in the reply table.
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
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

pub(crate) type Slot = mpsc::OwnedPermit<String>;

#[derive(Clone)]
pub(crate) struct Devtools {
    outgoing: mpsc::Sender<String>,
    pending: Pending,
    next: Arc<AtomicU64>,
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
    message: String,
}

impl Devtools {
    pub(crate) async fn connect(
        address: &str,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Event>), Error> {
        let (socket, _) = tokio_tungstenite::connect_async(address)
            .await
            .map_err(|error| Error::Engine(format!("the debug port refused: {error}")))?;
        let (mut sink, mut source) = socket.split();
        let (outgoing, mut messages) = mpsc::channel::<String>(OUTGOING);
        let (events_in, events) = mpsc::unbounded_channel();
        let pending = Pending::default();
        tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                if sink.send(Message::text(message)).await.is_err() {
                    return;
                }
            }
        });
        let replies = Arc::clone(&pending);
        tokio::spawn(async move {
            while let Some(Ok(message)) = source.next().await {
                let Message::Text(text) = message else {
                    continue;
                };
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
            let waiting =
                std::mem::take(&mut *replies.lock().unwrap_or_else(PoisonError::into_inner));
            for (_, waiter) in waiting {
                drop(waiter.send(Err(Error::Stopped)));
            }
        });
        Ok((
            Self {
                outgoing,
                pending,
                next: Arc::new(AtomicU64::new(1)),
            },
            events,
        ))
    }

    #[cfg(test)]
    pub(crate) fn idle() -> (Self, mpsc::Receiver<String>) {
        let (outgoing, messages) = mpsc::channel(OUTGOING);
        (
            Self {
                outgoing,
                pending: Pending::default(),
                next: Arc::new(AtomicU64::new(1)),
            },
            messages,
        )
    }

    pub(crate) async fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, Error> {
        let room = self
            .outgoing
            .clone()
            .reserve_owned()
            .await
            .map_err(|_| Error::Stopped)?;
        let answer = self.request(room, method, &params, session);
        tokio::time::timeout(CALL_LIMIT, answer.wait())
            .await
            .map_err(|_| Error::Engine(format!("{method} did not answer")))?
    }

    pub(crate) fn send(&self, method: &str, params: &Value, session: Option<&str>) {
        if !self.try_send(method, params, session) {
            tracing::debug!(method, "the debug connection is full");
        }
    }

    pub(crate) fn try_send(&self, method: &str, params: &Value, session: Option<&str>) -> bool {
        let Ok(permit) = self.outgoing.try_reserve() else {
            return false;
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let Some(message) = command(method, params, session, id) else {
            return false;
        };
        permit.send(message);
        true
    }

    pub(crate) fn reserve(&self) -> Option<Slot> {
        self.outgoing.clone().try_reserve_owned().ok()
    }

    pub(crate) fn send_reserved(
        &self,
        room: Slot,
        method: &str,
        params: &impl Serialize,
        session: &str,
    ) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if let Some(message) = command(method, params, Some(session), id) {
            room.send(message);
        }
    }

    pub(crate) fn request(
        &self,
        room: Slot,
        method: &str,
        params: &impl Serialize,
        session: Option<&str>,
    ) -> Answer {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = oneshot::channel();
        if let Some(message) = command(method, params, session, id) {
            self.pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id, reply);
            room.send(message);
        } else {
            drop(reply.send(Err(Error::Malformed)));
        }
        Answer {
            pending: Arc::clone(&self.pending),
            id,
            result,
        }
    }
}

fn command(
    method: &str,
    params: &impl Serialize,
    session: Option<&str>,
    id: u64,
) -> Option<String> {
    #[derive(Serialize)]
    struct Command<'a, P> {
        id: u64,
        method: &'a str,
        params: &'a P,
        #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
        session: Option<&'a str>,
    }

    serde_json::to_string(&Command {
        id,
        method,
        params,
        session,
    })
    .ok()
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
    let waiter = replies
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id);
    if let Some(waiter) = waiter {
        let outcome = match error {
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
    async fn cancelled_and_late_replies_do_not_accumulate_or_resolve_another_request() {
        let (devtools, _messages) = Devtools::idle();
        let old = devtools.request(devtools.reserve().unwrap(), "first", &json!({}), None);
        let id = old.id;
        let current = devtools.request(devtools.reserve().unwrap(), "second", &json!({}), None);
        drop(old);
        assert_eq!(devtools.pending.lock().unwrap().len(), 1);
        assert!(answer(
            &devtools.pending,
            Some(id),
            Some(json!("late")),
            None
        ));
        assert!(answer(
            &devtools.pending,
            Some(current.id),
            Some(json!("ok")),
            None
        ));
        assert_eq!(current.wait().await.unwrap(), "ok");
        assert!(devtools.pending.lock().unwrap().is_empty());
    }
}
