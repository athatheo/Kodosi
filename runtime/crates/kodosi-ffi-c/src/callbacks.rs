use std::cell::RefCell;

use super::{
    Arc, CancellationToken, Condvar, HashMap, KODOSI_FFI_OK, KODOSI_MAX_FRAME_BYTES,
    KODOSI_TERMINAL_CONTROL_MAX_BYTES, KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES, KodosiCallbacks, Mutex,
    MutexGuard, Uuid, c_void,
    subscriptions::{SubscriptionState, Subscriptions},
    terminal,
    video::Watch,
};

thread_local! {
    static CALLBACK_GATES: RefCell<Vec<*const Gate>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy)]
pub(super) struct UserData(pub(super) *mut c_void);
unsafe impl Send for UserData {}
unsafe impl Sync for UserData {}
impl UserData {
    pub(super) fn get(self) -> *mut c_void {
        self.0
    }
}

pub(super) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Default)]
pub(super) struct Gate {
    pub(super) state: Mutex<GateState>,
    idle: Condvar,
}
#[derive(Default)]
pub(super) struct GateState {
    closed: bool,
    pub(super) active: usize,
}
pub(super) struct Permit<'a>(&'a Gate);
impl Gate {
    pub(super) fn enter(&self) -> Option<Permit<'_>> {
        let mut state = lock(&self.state);
        if state.closed {
            return None;
        }
        state.active += 1;
        drop(state);
        Some(Permit(self))
    }
    pub(super) fn close(&self) {
        lock(&self.state).closed = true;
    }
    pub(super) fn is_done(&self) -> bool {
        let state = lock(&self.state);
        state.closed && state.active == 0
    }
    pub(super) fn wait(&self) {
        let mut state = lock(&self.state);
        while state.active != 0 {
            state = self
                .idle
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        drop(state);
    }
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        state.active -= 1;
        if state.active == 0 {
            self.0.idle.notify_all();
        }
    }
}
pub(super) struct CallbackScope;
impl CallbackScope {
    pub(super) fn enter(gate: &Gate) -> Self {
        CALLBACK_GATES.with_borrow_mut(|gates| gates.push(gate));
        Self
    }
    pub(super) fn within(gate: &Gate) -> bool {
        CALLBACK_GATES.with_borrow(|gates| gates.iter().any(|held| std::ptr::eq(*held, gate)))
    }
}
impl Drop for CallbackScope {
    fn drop(&mut self) {
        CALLBACK_GATES.with_borrow_mut(Vec::pop);
    }
}

pub(super) struct State {
    pub(super) callbacks: KodosiCallbacks,
    pub(super) userdata: UserData,
    pub(super) gate: Gate,
    pub(super) serial: Mutex<()>,
    pub(super) cancel: CancellationToken,
    pub(super) subscriptions: Mutex<Subscriptions>,
    pub(super) watches: Mutex<HashMap<Uuid, Arc<Watch>>>,
}
impl State {
    pub(super) fn catalog(&self, snapshot: &serde_json::Value) {
        let Some(sessions) = snapshot
            .get("sessions")
            .and_then(serde_json::Value::as_array)
        else {
            return;
        };
        let sessions = sessions
            .iter()
            .filter_map(|session| {
                session
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|id| Uuid::parse_str(id).ok())
            })
            .collect();
        lock(&self.subscriptions).catalog(sessions);
    }
    pub(super) fn subscription(
        &self,
        session: Uuid,
        id: &str,
        generation: u64,
    ) -> Option<Arc<SubscriptionState>> {
        lock(&self.subscriptions)
            .entries
            .get(&session)
            .filter(|entry| entry.matches(id, generation) && !entry.cancel.is_cancelled())
            .cloned()
    }
    pub(super) fn remove(&self, session: Uuid, token: &Arc<SubscriptionState>) {
        let mut registry = lock(&self.subscriptions);
        if registry
            .entries
            .get(&session)
            .is_some_and(|entry| Arc::ptr_eq(entry, token))
        {
            registry.entries.remove(&session);
        }
        if !registry.sessions.contains(&session) && !registry.entries.contains_key(&session) {
            registry.generations.remove(&session);
        }
    }
    pub(super) fn callback<R>(
        &self,
        subscription: Option<&SubscriptionState>,
        action: impl FnOnce() -> R,
    ) -> Option<R> {
        let _serial = match subscription {
            Some(subscription) => lock(&subscription.serial),
            None => lock(&self.serial),
        };
        let _permit = self.gate.enter()?;
        let _subscription = if let Some(subscription) = subscription {
            Some(subscription.gate.enter()?)
        } else {
            None
        };
        let _scope = CallbackScope::enter(&self.gate);
        Some(action())
    }
    pub(super) fn event(&self, mut event: serde_json::Value) {
        kodosi_runtime::text::render(&mut event, kodosi_runtime::text::language());
        let event = &event;
        let Ok(bytes) = serde_json::to_vec(event) else {
            return;
        };
        let kind = event.get("type").and_then(serde_json::Value::as_str);
        if bytes.len() > KODOSI_MAX_FRAME_BYTES {
            tracing::warn!(
                kind,
                bytes = bytes.len(),
                "an event was too long for the app, so it went nowhere"
            );
            return;
        }
        if kind == Some("sessions.snapshot") {
            self.catalog(event);
        }
        if kind.is_some_and(|kind| kind.starts_with("term.") && kind != "term.notification")
            && let Some(session) = event
                .get("sessionId")
                .and_then(serde_json::Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
        {
            let entry = lock(&self.subscriptions).entries.get(&session).cloned();
            if let Some(entry) = entry {
                self.send_control(&entry, event);
            }
        }
        if let Some(callback) = self.callbacks.on_event {
            self.callback(None, || unsafe {
                callback(bytes.as_ptr(), bytes.len(), self.userdata.get());
            });
        }
    }
    pub(super) fn control(&self, subscription: &SubscriptionState, mut payload: serde_json::Value) {
        kodosi_runtime::text::render(&mut payload, kodosi_runtime::text::language());
        self.send_control(subscription, &payload);
    }
    fn send_control(&self, subscription: &SubscriptionState, payload: &serde_json::Value) {
        let Ok(bytes) = serde_json::to_vec(payload) else {
            return;
        };
        if bytes.len() > KODOSI_TERMINAL_CONTROL_MAX_BYTES {
            return;
        }
        if let Some(callback) = self.callbacks.on_terminal_control {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    bytes.as_ptr(),
                    bytes.len(),
                    self.userdata.get(),
                );
            });
        }
    }
    pub(super) fn result(&self, subscription: &SubscriptionState, result: i32) {
        if let Some(callback) = self.callbacks.on_terminal_connect_result {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    result,
                    self.userdata.get(),
                );
            });
        }
    }
    pub(super) fn checkpoint(
        &self,
        subscription: &SubscriptionState,
        checkpoint: &terminal::Checkpoint,
        next_sequence: u64,
    ) -> bool {
        let bytes = checkpoint.snapshot();
        if bytes.is_empty() || bytes.len() > KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES {
            return false;
        }
        self.callbacks.on_terminal_checkpoint.and_then(|callback| {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    next_sequence,
                    checkpoint.rows(),
                    checkpoint.cols(),
                    checkpoint.console,
                    bytes.as_ptr(),
                    bytes.len(),
                    self.userdata.get(),
                )
            })
        }) == Some(KODOSI_FFI_OK)
    }
    pub(super) fn data(&self, subscription: &SubscriptionState, sequence: u64, bytes: &[u8]) {
        if let Some(callback) = self.callbacks.on_terminal_data {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    sequence,
                    bytes.as_ptr(),
                    bytes.len(),
                    self.userdata.get(),
                );
            });
        }
    }
    pub(super) fn close(&self) {
        self.gate.close();
        self.cancel.cancel();
        let entries: Vec<_> = lock(&self.subscriptions)
            .entries
            .drain()
            .map(|(_, value)| value)
            .collect();
        for entry in entries {
            entry.retire();
        }
        for (_, watch) in lock(&self.watches).drain() {
            watch.retire();
        }
    }
}
