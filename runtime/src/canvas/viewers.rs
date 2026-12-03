use std::collections::HashMap;

use tokio::sync::oneshot;
use uuid::Uuid;

use super::{CanvasHandle, CanvasRequest, PipeEnds, SCREEN_PIPE};
use crate::{terminal::SentFile, text::Text};

type Reply<T> = oneshot::Sender<Result<T, Text>>;

pub(crate) struct Viewers {
    canvas: CanvasHandle,
    connected: HashMap<Uuid, String>,
    owner: Option<String>,
}

impl Viewers {
    pub(crate) fn of(canvas: CanvasHandle) -> Self {
        Self {
            canvas,
            connected: HashMap::new(),
            owner: None,
        }
    }

    pub(crate) fn reset(&mut self, owner: Option<String>) {
        self.connected.clear();
        self.owner = owner;
    }

    pub(crate) fn connect(&mut self, connection: Uuid, user: String) -> bool {
        let room = self.connected.len() < crate::protocol::TERMINAL_VIEWERS_MOST
            || self.connected.contains_key(&connection);
        if room {
            self.connected.insert(connection, user);
        }
        room
    }

    pub(crate) fn disconnect(&mut self, connection: Uuid) {
        self.connected.remove(&connection);
    }

    pub(crate) fn users(&self) -> impl Iterator<Item = &String> {
        self.connected.values()
    }

    pub(crate) const fn owner(&self) -> Option<&String> {
        self.owner.as_ref()
    }

    pub(crate) fn owns(&self, connection: Uuid) -> bool {
        self.owner.is_some() && self.connected.get(&connection) == self.owner.as_ref()
    }

    pub(crate) fn person(&self, connection: Uuid) -> String {
        self.connected
            .get(&connection)
            .cloned()
            .unwrap_or_else(|| connection.to_string())
    }

    pub(crate) fn open(&self, connection: Uuid, key: String, name: String, reply: Reply<PipeEnds>) {
        if key == SCREEN_PIPE && !self.owns(connection) {
            drop(reply.send(Err(not_the_owner())));
            return;
        }
        let (canvas, person) = (self.canvas.clone(), self.person(connection));
        tokio::spawn(async move {
            let ends = canvas
                .document(&key, connection.to_string(), person, name, false)
                .await;
            drop(reply.send(ends));
        });
    }

    pub(crate) fn ask(
        &self,
        connection: Uuid,
        request: CanvasRequest,
        reply: Reply<serde_json::Value>,
    ) {
        if request == CanvasRequest::ShowScreen && !self.owns(connection) {
            drop(reply.send(Err(not_the_owner())));
            return;
        }
        let canvas = self.canvas.clone();
        tokio::spawn(async move {
            let answer = canvas.request(request).await.and_then(|answer| {
                serde_json::to_value(answer).map_err(|error| Text::plain(error.to_string()))
            });
            drop(reply.send(answer));
        });
    }

    pub(crate) fn take(&self, file: SentFile, page: bool, reply: Reply<serde_json::Value>) {
        let canvas = self.canvas.clone();
        tokio::spawn(async move {
            let attached = canvas
                .attach(file, page)
                .await
                .map(|key| serde_json::json!({ "key": key }));
            drop(reply.send(attached));
        });
    }
}

fn not_the_owner() -> Text {
    text!("Only the devices of this computer's owner watch its screen.")
}
