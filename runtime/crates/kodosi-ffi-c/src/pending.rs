use kodosi_runtime::text::Text;
use serde_json::{Value, json};

use super::{
    Arc, CommandEnvelope, HashMap, Instance, KODOSI_FFI_BUSY, KODOSI_FFI_DESER_FAILED,
    KODOSI_FFI_OK, Mutex, State, lock,
};

const MAX_PENDING: usize = 256;

fn late() -> Text {
    kodosi_runtime::text!("No answer arrived in time, and Kodosi did not send the request again.")
}

struct Request {
    operation: &'static str,
    deadline: tokio::time::Instant,
}

#[derive(Default)]
pub(super) struct Pending {
    changed: tokio::sync::Notify,
    requests: Mutex<HashMap<String, Request>>,
    scope: Mutex<(Option<String>, u64)>,
}

impl Pending {
    pub(super) fn submit(&self, envelope: &CommandEnvelope, send: impl FnOnce() -> i32) -> i32 {
        let operation = envelope.command.operation();
        if !kodosi_runtime::protocol::answers(operation) {
            return send();
        }
        let id = envelope.command.request_id();
        let deadline =
            tokio::time::Instant::now() + kodosi_runtime::protocol::answer_time(operation);
        let mut requests = lock(&self.requests);
        if requests.contains_key(id) {
            return KODOSI_FFI_DESER_FAILED;
        }
        if requests.len() >= MAX_PENDING {
            return KODOSI_FFI_BUSY;
        }
        // Both links enqueue synchronously. A successful enqueue must be
        // visible here before the receiver can consume its answer.
        let result = send();
        if result == KODOSI_FFI_OK {
            let earlier = requests.values().all(|request| request.deadline > deadline);
            requests.insert(
                id.to_owned(),
                Request {
                    operation,
                    deadline,
                },
            );
            drop(requests);
            if earlier {
                self.changed.notify_one();
            }
        }
        result
    }

    // A snapshot can restore the current state after a broadcast overrun,
    // but it cannot reconstruct the outcome of an individual command.
    pub(super) fn monitor(self: &Arc<Self>, instance: &Instance) -> bool {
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
                    () = deadline => pending.expire(&state),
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
            let waiting = if kodosi_runtime::protocol::is_final(kind) {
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
        let until = tokio::time::Instant::now()
            + kodosi_runtime::protocol::APPROVAL_WAIT
            + kodosi_runtime::protocol::answer_time(operation);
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
            entry.deadline = entry.deadline.max(
                tokio::time::Instant::now()
                    + kodosi_runtime::protocol::APPROVAL_WAIT
                    + kodosi_runtime::protocol::answer_time(entry.operation),
            );
        }
    }

    fn refuse(&self, state: &State, request: &str, operation: &str, message: &Value) {
        let area = operation.split('.').next().unwrap_or(operation);
        state.event(self.scoped(json!({"type":format!("{area}.error"),
            "requestId":request,"operation":operation,"message":message})));
    }
    #[cfg(feature = "host")]
    pub(super) fn fail(&self, state: &State, request: &str, message: &Value) {
        let entry = lock(&self.requests).remove(request);
        if let Some(entry) = entry {
            self.refuse(state, request, entry.operation, message);
        }
    }
    #[cfg(feature = "host")]
    pub(super) fn fail_all(&self, state: &State, message: &Value) {
        let requests: Vec<_> = lock(&self.requests).drain().collect();
        for (request, entry) in requests {
            self.refuse(state, &request, entry.operation, message);
        }
    }
    fn expire(&self, state: &State) {
        let now = tokio::time::Instant::now();
        let due: Vec<_> = lock(&self.requests)
            .extract_if(|_, entry| entry.deadline <= now)
            .collect();
        for (request, entry) in due {
            self.refuse(state, &request, entry.operation, &json!(late()));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{CancellationToken, Gate, KodosiCallbacks, Subscriptions, UserData, Uuid, c_void};
    use std::time::Duration;

    unsafe extern "C" fn record(json: *const u8, length: usize, userdata: *mut c_void) {
        let events = unsafe { &*userdata.cast::<Mutex<Vec<Value>>>() };
        let json = unsafe { std::slice::from_raw_parts(json, length) };
        lock(events).push(serde_json::from_slice(json).unwrap());
    }

    fn recording(events: &Mutex<Vec<Value>>) -> State {
        State {
            callbacks: KodosiCallbacks {
                on_event: Some(record),
                on_terminal_data: None,
                on_terminal_control: None,
                on_terminal_connect_result: None,
                on_terminal_checkpoint: None,
                on_video_frame: None,
                on_video_message: None,
                on_video_stale: None,
                on_video_sound: None,
            },
            userdata: UserData(std::ptr::from_ref(events).cast_mut().cast()),
            gate: Gate::default(),
            serial: Mutex::new(()),
            cancel: CancellationToken::new(),
            subscriptions: Mutex::new(Subscriptions::default()),
            watches: Mutex::new(HashMap::new()),
        }
    }

    #[test]
    fn each_request_hears_one_answer_in_the_current_account() {
        let events = Mutex::new(Vec::<Value>::new());
        let state = recording(&events);
        let pending = Pending::default();
        let now = tokio::time::Instant::now();
        for (request, operation, deadline) in [
            ("asked", "friends.refresh", now + Duration::from_secs(1)),
            ("waiting", "auth.login.start", now),
        ] {
            lock(&pending.requests).insert(
                request.to_owned(),
                Request {
                    operation,
                    deadline,
                },
            );
        }
        let answer = json!({"type":"friends.result","requestId":"asked","accountUserId":"me","accountEpoch":7});
        pending.deliver(
            &state,
            json!({"type":"auth.ready","accountUserId":"me","accountEpoch":7,"userId":"me"}),
        );
        pending.deliver(&state, answer.clone());
        pending.deliver(&state, answer.clone());
        pending.deliver(&state, json!({"type":"friends.result","requestId":"foreign","accountUserId":"me","accountEpoch":7}));
        pending.expire(&state);
        pending.deliver(&state, json!({"type":"auth.browser","requestId":"waiting","accountUserId":"me","accountEpoch":7}));
        let heard = lock(&events).clone();
        assert_eq!(heard.len(), 3, "{heard:?}");
        assert_eq!(heard[1], answer);
        assert_eq!(
            heard[2],
            json!({"type":"auth.error","requestId":"waiting","operation":"auth.login.start",
                "message":late().to_string(),"accountUserId":"me","accountEpoch":7})
        );
    }

    #[test]
    fn a_request_that_the_owner_has_to_allow_waits_as_long_as_the_question() {
        let events = Mutex::new(Vec::<Value>::new());
        let state = recording(&events);
        let pending = Pending::default();
        let now = tokio::time::Instant::now();
        for (request, operation) in [
            ("share", "session.share"),
            ("list", "friends.refresh"),
            ("behind", "session.attachProject"),
        ] {
            lock(&pending.requests).insert(
                request.to_owned(),
                Request {
                    operation,
                    deadline: now,
                },
            );
        }
        pending.deliver(
            &state,
            json!({"type":"sharing.approval","approvalId":Uuid::now_v7(),"operation":"session.share",
                "title":"Share?","message":"Ben gets full control.","confirm":"Share","from":"app",
                "accountUserId":"me","accountEpoch":7}),
        );
        pending.deliver(
            &state,
            json!({"type":"sharing.waiting","requestId":"behind","operation":"session.attachProject",
                "message":"Waiting for an earlier request to end.","accountUserId":"me","accountEpoch":7}),
        );
        pending.expire(&state);
        let mut waiting = lock(&pending.requests).keys().cloned().collect::<Vec<_>>();
        waiting.sort();
        assert_eq!(waiting, ["behind", "share"]);
        let heard = lock(&events).clone();
        assert_eq!(
            heard
                .iter()
                .map(|event| event["type"].as_str())
                .collect::<Vec<_>>(),
            [Some("sharing.approval"), Some("friends.error")],
            "the wait is not the app's to hear"
        );
    }
}
