//! The requests of the app that wait for an answer. Each gets one, also when the runtime gives none.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use kodosi_runtime::{CommandEnvelope, EventBody, WAITING_COMMANDS, protocol, text};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::{
    KODOSI_FFI_BUSY, KODOSI_FFI_DESER_FAILED,
    callbacks::{State, lock},
    instance::{Done, Instance},
};

fn late() -> text::Text {
    text!("The request timed out. Kodosi did not send it again.")
}

struct Request {
    operation: &'static str,
    deadline: Instant,
}

/// When a request is answered at the latest that the owner may think about first.
fn decided(operation: &str) -> Instant {
    Instant::now() + protocol::APPROVAL_WAIT + protocol::answer_time(operation)
}

#[derive(Default)]
pub(super) struct Pending {
    changed: tokio::sync::Notify,
    requests: Mutex<HashMap<String, Request>>,
    scope: Mutex<(Option<String>, u64)>,
}

impl Pending {
    pub(super) fn submit(
        &self,
        envelope: CommandEnvelope,
        send: impl FnOnce(CommandEnvelope) -> Done,
    ) -> Done {
        let operation = envelope.command.operation();
        if !protocol::answers(operation) {
            return send(envelope);
        }
        let deadline = Instant::now() + protocol::answer_time(operation);
        let request = Request {
            operation,
            deadline,
        };
        // The lock stays until the request stands in the list, so that no answer comes before it.
        let mut requests = lock(&self.requests);
        let id = envelope.command.request_id().to_owned();
        if requests.contains_key(&id) {
            return Err(KODOSI_FFI_DESER_FAILED);
        }
        if requests.len() >= WAITING_COMMANDS {
            return Err(KODOSI_FFI_BUSY);
        }
        send(envelope)?;
        requests.insert(id, request);
        self.changed.notify_one();
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(super) fn waiting(&self, command: &CommandEnvelope) -> bool {
        !protocol::answers(command.command.operation())
            || lock(&self.requests).contains_key(command.command.request_id())
    }

    pub(super) fn monitor(self: &Arc<Self>, instance: &Instance) -> Done {
        let pending = Arc::clone(self);
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            loop {
                let next = lock(&pending.requests)
                    .values()
                    .map(|request| request.deadline)
                    .min();
                let deadline = async {
                    match next {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    biased;
                    () = state.cancel.cancelled() => return,
                    () = pending.changed.notified() => {},
                    () = deadline => pending.expire(&state, Instant::now()),
                }
            }
        })
    }

    fn scoped(&self, mut event: Value) -> Value {
        let (user, epoch) = lock(&self.scope).clone();
        event["accountUserId"] = json!(user);
        event["accountEpoch"] = json!(epoch);
        event
    }
    pub(super) fn deliver(&self, state: &State, event: Value) {
        match event.get("type").and_then(Value::as_str) {
            Some("sharing.approval") => self.wait_for_the_owner(&event),
            Some("sharing.waiting") => {
                self.wait_behind(&event);
                return;
            }
            _ => {}
        }
        if let Some(request) = event.get("requestId").and_then(Value::as_str) {
            let kind = event
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mut requests = lock(&self.requests);
            let waiting = if protocol::is_final(kind) {
                requests.remove(request).is_some()
            } else {
                requests.contains_key(request)
            };
            drop(requests);
            if !waiting {
                return;
            }
        }
        if let Some(epoch) = event.get("accountEpoch").and_then(Value::as_u64) {
            let user = event
                .get("accountUserId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            *lock(&self.scope) = (user, epoch);
        }
        state.event(event);
    }
    fn wait_for_the_owner(&self, question: &Value) {
        let Some(operation) = question.get("operation").and_then(Value::as_str) else {
            return;
        };
        let until = decided(operation);
        for request in lock(&self.requests)
            .values_mut()
            .filter(|request| request.operation == operation)
        {
            request.deadline = request.deadline.max(until);
        }
    }

    fn wait_behind(&self, waiting: &Value) {
        let Some(request) = waiting.get("requestId").and_then(Value::as_str) else {
            return;
        };
        if let Some(entry) = lock(&self.requests).get_mut(request) {
            entry.deadline = entry.deadline.max(decided(entry.operation));
        }
    }

    fn refuse(
        &self,
        state: &State,
        request: &str,
        operation: &str,
        message: text::Text,
        cause: Option<protocol::ErrorCause>,
    ) {
        let event = EventBody::failed(request, operation, message, cause);
        state.event(self.scoped(json!(event)));
    }
    #[cfg(feature = "host")]
    pub(super) fn fail(&self, state: &State, request: &str, message: text::Text) {
        let entry = lock(&self.requests).remove(request);
        if let Some(entry) = entry {
            self.refuse(state, request, entry.operation, message, None);
        }
    }
    #[cfg(feature = "host")]
    pub(super) fn fail_all(&self, state: &State, message: &text::Text) {
        let requests: Vec<_> = lock(&self.requests).drain().collect();
        for (request, entry) in requests {
            self.give_up(state, &request, entry.operation, message.clone());
        }
    }
    fn expire(&self, state: &State, now: Instant) {
        let due: Vec<_> = lock(&self.requests)
            .extract_if(|_, entry| entry.deadline <= now)
            .collect();
        for (request, entry) in due {
            self.give_up(state, &request, entry.operation, late());
        }
    }
    /// Answers for a runtime that does not. Nobody knows whether the request worked.
    fn give_up(&self, state: &State, request: &str, operation: &str, message: text::Text) {
        let cause = if protocol::only_renews(operation) {
            protocol::ErrorCause::Refresh
        } else {
            protocol::ErrorCause::TimedOut
        };
        self.refuse(state, request, operation, message, Some(cause));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::tests;
    use uuid::Uuid;

    fn heard(state: &State) -> Vec<Value> {
        let mut json = vec![0; 4096];
        std::iter::from_fn(|| match state.events.read(&mut json).1 {
            0 => None,
            length => Some(serde_json::from_slice(&json[..length]).unwrap()),
        })
        .collect()
    }

    fn submit(pending: &Pending, mut command: Value) -> Uuid {
        let id = Uuid::now_v7();
        command["requestId"] = json!(id);
        command["accountUserId"] = Value::Null;
        command["accountEpoch"] = json!(0);
        let envelope = serde_json::from_value(command).unwrap();
        assert_eq!(pending.submit(envelope, |_| Ok(())), Ok(()));
        id
    }

    #[test]
    fn a_request_ends_once_and_waits_as_long_as_the_owner_may_think() {
        let state = tests::state(tests::NO_CALLBACKS, &());
        let pending = Pending::default();
        let (session, incarnation) = (Uuid::now_v7(), Uuid::now_v7());
        let share = submit(
            &pending,
            json!({"type":"session.share","sessionId":session,
            "expectedRuntimeIncarnationId":incarnation,"userIds":[Uuid::now_v7()],"expectedUserIds":[]}),
        );
        let lost = submit(&pending, json!({"type":"friends.refresh"}));
        let behind = submit(
            &pending,
            json!({"type":"session.attachProject","sessionId":session,
            "expectedRuntimeIncarnationId":incarnation,"projectId":null,"expectedProjectId":null,"expectedUserIds":[]}),
        );
        pending.deliver(
            &state,
            json!({"type":"sharing.approval","approvalId":Uuid::now_v7(),"operation":"session.share",
                "title":"Share?","message":"Ben gets full control.","confirm":"Share","from":"app",
                "accountUserId":"me","accountEpoch":7}),
        );
        pending.deliver(
            &state,
            json!({"type":"sharing.waiting","requestId":behind,"operation":"session.attachProject",
                "message":"Waiting for an earlier request to end.","accountUserId":"me","accountEpoch":7}),
        );
        pending.expire(
            &state,
            Instant::now() + protocol::answer_time("friends.refresh"),
        );
        pending.deliver(
            &state,
            json!({"type":"command.done","requestId":lost,"accountUserId":"me","accountEpoch":7}),
        );
        for request in [behind, share, share] {
            pending.deliver(&state, json!({"type":"command.done","requestId":request,"accountUserId":"me","accountEpoch":7}));
        }
        let heard = heard(&state);
        let types: Vec<_> = heard.iter().map(|event| event["type"].as_str()).collect();
        assert_eq!(
            types,
            [
                Some("sharing.approval"),
                Some("command.error"),
                Some("command.done"),
                Some("command.done")
            ],
            "the wait is not the app's to hear, and no answer comes twice"
        );
        assert_eq!(heard[1]["message"], late().to_string());
    }
}
