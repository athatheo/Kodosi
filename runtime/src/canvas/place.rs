use std::path::PathBuf;

use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Canvas, CanvasHandle, Viewers};
use crate::{
    network::{FileUse, HostFile, HostRequest, PublishedFrame, TerminalControl},
    terminal::{SessionChange, TerminalMetadata},
    text::Text,
};

const REQUESTS: usize = 64;

#[derive(Clone)]
pub(crate) struct Place {
    pub(crate) incarnation_id: Uuid,
    pub(crate) canvas: CanvasHandle,
    pub(crate) host_requests: mpsc::Sender<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    closed: CancellationToken,
}

impl Place {
    pub(crate) fn open(
        id: Uuid,
        folder: PathBuf,
        canvas: CanvasHandle,
        changes: mpsc::Sender<SessionChange>,
    ) -> Self {
        canvas.moved_to(folder.clone());
        let (host_requests, requests) = mpsc::channel(REQUESTS);
        let (output, _) = broadcast::channel(REQUESTS);
        let closed = CancellationToken::new();
        let actor = Actor {
            id,
            folder,
            shown: canvas.state(),
            screen_available: canvas.screen_availability(),
            viewers: Viewers::of(canvas.clone()),
            canvas: canvas.clone(),
            requests,
            output: output.clone(),
            changes,
            untold: false,
            closed: closed.clone(),
        };
        tokio::spawn(actor.run());
        Self {
            incarnation_id: Uuid::now_v7(),
            canvas,
            host_requests,
            output,
            closed,
        }
    }

    pub(crate) fn output(&self) -> broadcast::Receiver<PublishedFrame> {
        self.output.subscribe()
    }

    pub(crate) fn close(&self, forget: bool) -> impl Future<Output = ()> + use<> {
        self.closed.cancel();
        self.canvas.end(forget)
    }
}

struct Actor {
    id: Uuid,
    folder: PathBuf,
    canvas: CanvasHandle,
    shown: watch::Receiver<Canvas>,
    screen_available: watch::Receiver<bool>,
    viewers: Viewers,
    requests: mpsc::Receiver<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    changes: mpsc::Sender<SessionChange>,
    untold: bool,
    closed: CancellationToken,
}

impl Actor {
    async fn run(mut self) {
        let telling = self.changes.clone();
        loop {
            tokio::select! {
                () = self.closed.cancelled() => break,
                request = self.requests.recv() => match request {
                    Some(request) => self.take(request),
                    None => break,
                },
                changed = self.shown.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    self.untold = true;
                    self.publish();
                }
                Ok(()) = self.screen_available.changed() => self.publish(),
                room = telling.reserve(), if self.untold => {
                    let Ok(room) = room else { break };
                    self.untold = false;
                    room.send(SessionChange::Canvas { id: self.id });
                }
            }
        }
        drop(self.output.send(PublishedFrame::Closed {
            reason: text!("The session stopped."),
            final_sequence: 0,
        }));
    }

    fn publish(&self) {
        drop(self.output.send(PublishedFrame::Metadata(TerminalMetadata {
            connected_users: Vec::new(),
            directory: Some(self.folder.to_string_lossy().into_owned()),
            repository_dir: None,
            title: None,
            program: None,
            account: None,
            settings: None,
            pending: None,
            status: None,
            context: None,
            canvas: self.canvas.current().map(Box::new),
            screen_available: *self.screen_available.borrow(),
            face: None,
            helpers: 0,
            look: crate::terminal::TerminalLook::default(),
            stopped: false,
            changes: None,
        })));
    }

    fn take(&mut self, request: HostRequest) {
        match request {
            HostRequest::ResetPresence { owner } => self.viewers.reset(owner),
            HostRequest::Connected {
                connection_id,
                user_id,
                device_id,
                lifetime,
            } => {
                if self
                    .viewers
                    .connect(connection_id, user_id, device_id, lifetime)
                {
                    self.publish();
                }
            }
            HostRequest::Disconnected { connection_id } => self.viewers.disconnect(connection_id),
            HostRequest::Document {
                connection_id,
                key,
                name,
                reply,
            } => self.viewers.open(connection_id, key, name, reply),
            HostRequest::Control {
                authorization,
                reply,
                ..
            }
            | HostRequest::File {
                authorization,
                reply,
                ..
            } if authorization.is_cancelled() => {
                drop(reply.send(Err(text!(
                    "This connection to the session is no longer authorized."
                ))));
            }
            HostRequest::Control {
                connection_id,
                control: TerminalControl::Canvas { request },
                reply,
                ..
            } => self.viewers.ask(connection_id, request, reply),
            HostRequest::File {
                connection_id,
                file: HostFile::Whole(file),
                to: FileUse::Dosi,
                reply,
                ..
            } if self.viewers.owns(connection_id) => {
                let Some(owner) = self
                    .viewers
                    .owner()
                    .and_then(|owner| Uuid::parse_str(owner).ok())
                else {
                    drop(reply.send(Err(no_terminal())));
                    return;
                };
                let root = crate::dosi::attachments::folder(&self.folder, Some(owner));
                tokio::spawn(async move {
                    let result = crate::dosi::attachments::keep(root, file)
                        .await
                        .map(|file| serde_json::json!({"key": file.sha256}))
                        .map_err(|error| error.text());
                    drop(reply.send(result));
                });
            }
            HostRequest::File {
                file: HostFile::Whole(file),
                to: to @ (FileUse::Canvas | FileUse::Page),
                reply,
                ..
            } => self.viewers.take(file, to == FileUse::Page, reply),
            HostRequest::Control { reply, .. } | HostRequest::File { reply, .. } => {
                drop(reply.send(Err(no_terminal())));
            }
            HostRequest::Bootstrap { reply, .. } => drop(reply.send(Err(no_terminal()))),
        }
    }
}

fn no_terminal() -> Text {
    Text::plain("This session has a canvas and no terminal.")
}
