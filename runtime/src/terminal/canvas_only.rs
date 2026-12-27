//! A canvas without a terminal that other devices view like a session: the one of Dosi.

use std::path::PathBuf;

use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Said, SessionChange, TerminalMetadata};
use crate::{
    canvas::{Canvas, CanvasHandle, Viewers},
    network::{FileUse, HostFile, HostRequest, PublishedFrame, TerminalControl},
    shared_screen::ScreenState,
    text::Text,
};

const REQUESTS: usize = 64;

#[derive(Clone)]
pub(crate) struct CanvasOnly {
    pub(crate) incarnation_id: Uuid,
    pub(crate) canvas: CanvasHandle,
    pub(crate) host_requests: mpsc::Sender<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    closed: CancellationToken,
}

impl CanvasOnly {
    pub(crate) fn open(
        id: Uuid,
        folder: PathBuf,
        canvas: CanvasHandle,
        changes: mpsc::Sender<SessionChange>,
    ) -> Self {
        let canvas = canvas.without_terminal();
        canvas.moved_to(folder.clone());
        let (host_requests, requests) = mpsc::channel(REQUESTS);
        let (output, _) = broadcast::channel(REQUESTS);
        let closed = CancellationToken::new();
        let task = Task {
            id,
            folder,
            shown: canvas.state(),
            window: canvas.desktop.subscribe(),
            screen_state: canvas.screen_state(),
            viewers: Viewers::of(canvas.clone()),
            canvas: canvas.clone(),
            requests,
            output: output.clone(),
            changes,
            untold: false,
            closed: closed.clone(),
        };
        tokio::spawn(task.run());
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

struct Task {
    id: Uuid,
    folder: PathBuf,
    canvas: CanvasHandle,
    shown: watch::Receiver<Canvas>,
    window: watch::Receiver<Option<u64>>,
    screen_state: watch::Receiver<ScreenState>,
    viewers: Viewers,
    requests: mpsc::Receiver<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    changes: mpsc::Sender<SessionChange>,
    untold: bool,
    closed: CancellationToken,
}

impl Task {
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
                Ok(()) = self.window.changed() => {
                    self.untold = true;
                    self.publish();
                }
                Ok(()) = self.screen_state.changed() => self.publish(),
                room = telling.reserve(), if self.untold => {
                    let Ok(room) = room else { break };
                    self.untold = false;
                    room.send(SessionChange::Here {
                        id: self.id,
                        said: Said::News,
                    });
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
            directory: Some(self.folder.to_string_lossy().into_owned()),
            canvas: self.canvas.current().map(Box::new),
            window_changes: *self.window.borrow(),
            screen_available: self.screen_state.borrow().is_available(),
            ..TerminalMetadata::default()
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
            HostRequest::Pipe {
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
