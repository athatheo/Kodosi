use std::collections::HashMap;

use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{CanvasHandle, CanvasRequest, PipeEnds, SCREEN_PIPE};
use crate::{
    desktop::{Viewer, WINDOW_PIPE},
    terminal::SentFile,
    text::Text,
};

type Reply<T> = oneshot::Sender<Result<T, Text>>;

pub(crate) struct Viewers {
    canvas: CanvasHandle,
    connected: HashMap<Uuid, (String, String, CancellationToken)>,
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
        for (_, (_, _, lifetime)) in self.connected.drain() {
            lifetime.cancel();
        }
        self.owner = owner;
    }

    pub(crate) fn connect(
        &mut self,
        connection: Uuid,
        user: String,
        device: String,
        lifetime: CancellationToken,
    ) -> bool {
        let room = self.connected.len() < crate::protocol::TERMINAL_VIEWERS_MOST
            || self.connected.contains_key(&connection);
        if room {
            self.disconnect(connection);
            self.connected.insert(connection, (user, device, lifetime));
        }
        room
    }

    pub(crate) fn disconnect(&mut self, connection: Uuid) {
        if let Some((_, _, lifetime)) = self.connected.remove(&connection) {
            lifetime.cancel();
        }
    }

    pub(crate) fn users(&self) -> impl Iterator<Item = &String> {
        self.connected
            .values()
            .filter(|(_, _, life)| !life.is_cancelled())
            .map(|(user, _, _)| user)
    }

    pub(crate) const fn owner(&self) -> Option<&String> {
        self.owner.as_ref()
    }

    pub(crate) fn owns(&self, connection: Uuid) -> bool {
        self.owner_device(connection).is_some()
    }

    fn owner_device(&self, connection: Uuid) -> Option<Viewer> {
        let (user, device, lifetime) = self.connected.get(&connection)?;
        (self.owner.as_ref() == Some(user) && !device.is_empty() && !lifetime.is_cancelled()).then(
            || Viewer::Remote {
                connection,
                device: device.clone(),
                lifetime: lifetime.clone(),
            },
        )
    }

    pub(crate) fn person(&self, connection: Uuid) -> String {
        self.connected
            .get(&connection)
            .map(|(user, _, _)| user.clone())
            .unwrap_or_else(|| connection.to_string())
    }

    pub(crate) fn open(&self, connection: Uuid, key: String, name: String, reply: Reply<PipeEnds>) {
        if key == WINDOW_PIPE {
            let Some(owner) = self.owner_device(connection) else {
                drop(reply.send(Err(not_the_owner())));
                return;
            };
            let desktop = self.canvas.desktop.clone();
            let person = self.person(connection);
            tokio::spawn(async move {
                drop(reply.send(desktop.watch(owner, person, name).await));
            });
            return;
        }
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
        if let CanvasRequest::Desktop { intent } = request {
            let Some(owner) = self.owner_device(connection) else {
                drop(reply.send(Err(not_the_owner())));
                return;
            };
            let desktop = self.canvas.desktop.clone();
            tokio::spawn(async move {
                let answer = desktop.owner(owner, intent).await;
                drop(reply.send(serde_json::to_value(answer).map_err(|_| not_the_owner())));
            });
            return;
        }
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
