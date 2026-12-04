use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, watch};
use uuid::Uuid;

use super::{Runtime, saver::Saver};
use crate::{
    canvas::{CanvasHandle, Place},
    network::{HostRequest, LocalPublication, PublishedFrame, PublishedMark},
    protocol::SessionEntry,
};

const NAME: &str = "Dosi";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    screen: bool,
}

impl Shown {
    fn of(canvas: &CanvasHandle) -> Self {
        Self {
            paths: canvas
                .paths()
                .into_iter()
                .filter_map(|path| path.into_string().ok())
                .collect(),
            browser: canvas.address(),
            screen: canvas.holds_screen(),
        }
    }
}

pub(super) struct Kept {
    shown: Shown,
    saver: Saver,
}

impl Kept {
    pub(super) fn load(data_root: &Path) -> Self {
        let file = data_root.join("dosi").join("canvas.json");
        let shown = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            shown,
            saver: Saver::file(file, "what Dosi's canvas shows"),
        }
    }

    fn keep(&mut self, shown: Shown) {
        if self.shown == shown {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&shown) {
            self.saver.save(bytes);
        }
        self.shown = shown;
    }

    /// Forgets a file that is gone, also while Dosi's canvas is closed.
    pub(super) fn forget(&mut self, file: &Path) {
        let mut shown = self.shown.clone();
        shown.paths.retain(|path| Path::new(path) != file);
        self.keep(shown);
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

pub(super) struct DosiCanvas {
    pub(super) id: Uuid,
    pub(super) place: Place,
    pub(super) entry: SessionEntry,
    pub(super) published: bool,
}

impl DosiCanvas {
    pub(super) fn publication(
        &self,
    ) -> (
        LocalPublication,
        mpsc::Sender<HostRequest>,
        broadcast::Receiver<PublishedFrame>,
        PublishedMark,
    ) {
        (
            LocalPublication {
                session_id: self.id,
                incarnation_id: self.place.incarnation_id,
                name: NAME.to_owned(),
                project_id: None,
                project_sequence: 0,
                shared_with: BTreeSet::new(),
                restored_from: None,
                dosi: true,
            },
            self.place.host_requests.clone(),
            self.place.output(),
            watch::channel(None).1,
        )
    }
}

impl Runtime {
    pub(super) fn keep_dosi_canvas(&mut self) {
        match (self.dosi.is_on(), self.dosi_canvas.is_some()) {
            (true, false) => self.open_dosi_canvas(),
            (false, true) => self.close_dosi_canvas(),
            _ => {}
        }
    }

    pub(super) fn show_on_dosis_canvas(&self, file: &Path) {
        let Some(canvas) = &self.dosi_canvas else {
            return;
        };
        let show = crate::canvas::Show {
            paths: vec![file.to_owned()],
            address: None,
            browser_as_it_is: false,
            screen: None,
            folder: file.parent().map_or_else(PathBuf::new, Path::to_owned),
            session: canvas.id.to_string(),
            agent: None,
        };
        let handle = canvas.place.canvas.clone();
        tokio::spawn(async move {
            if let Err(problem) = handle.show(show).await {
                tracing::warn!(%problem, "Dosi's canvas did not show the file");
            }
        });
    }

    pub(super) fn take_off_dosis_canvas(&mut self, file: PathBuf) {
        self.dosi_shown.forget(&file);
        let Some(canvas) = &self.dosi_canvas else {
            return;
        };
        let handle = canvas.place.canvas.clone();
        tokio::spawn(async move {
            if let Err(problem) = handle.take_off(&file).await {
                tracing::warn!(%problem, "Dosi's canvas still shows a file that is gone");
            }
        });
    }

    fn open_dosi_canvas(&mut self) {
        let folder = match self.dosi.folder() {
            Ok(folder) => folder,
            Err(error) => {
                tracing::warn!(%error, "Dosi's folder is not ready, so Dosi has no canvas yet");
                return;
            }
        };
        let id = Uuid::now_v7();
        let canvas = CanvasHandle::spawn(id, &self.config.data_root, self.services.clone());
        let shown = self.dosi_shown.shown.clone();
        canvas.restore(
            shown.paths.into_iter().map(PathBuf::from).collect(),
            shown.browser,
            shown.screen,
            id,
        );
        let place = Place::open(id, folder.clone(), canvas, self.changes.clone());
        let mut entry = SessionEntry {
            dosi: true,
            ..SessionEntry::started(
                id,
                place.incarnation_id,
                NAME.to_owned(),
                &folder,
                self.scope.user.clone(),
                self.look.now(),
            )
        };
        entry.host_name = Some(crate::network::host_label());
        entry.host_device_id = self.network.identity().map(|identity| identity.device_id);
        self.dosi_canvas = Some(Box::new(DosiCanvas {
            id,
            place,
            entry,
            published: false,
        }));
        self.tell_dosi_canvases();
        self.publish_locals();
    }

    fn close_dosi_canvas(&mut self) {
        let Some(canvas) = self.dosi_canvas.take() else {
            return;
        };
        tokio::spawn(canvas.place.close(true));
        if canvas.published || self.publishing.contains(&canvas.id) {
            self.retiring.insert(canvas.id);
        }
        self.tell_dosi_canvases();
    }

    pub(super) fn stop_dosi_canvas(&self) -> impl Future<Output = ()> + use<> {
        let closing = self
            .dosi_canvas
            .as_ref()
            .map(|canvas| canvas.place.close(false));
        async move {
            if let Some(closing) = closing {
                closing.await;
            }
        }
    }

    pub(super) fn sync_dosi_canvas(&mut self, id: Uuid) -> bool {
        let Some(canvas) = self.dosi_canvas.as_mut().filter(|canvas| canvas.id == id) else {
            return false;
        };
        self.dosi_shown.keep(Shown::of(&canvas.place.canvas));
        let current = canvas.place.canvas.current();
        if canvas.entry.canvas != current {
            canvas.entry.canvas = current;
            self.tell_dosi_canvases();
        }
        true
    }

    pub(super) fn dosi_canvas_published(&mut self, id: Uuid, incarnation: Uuid) -> bool {
        let Some(canvas) = self
            .dosi_canvas
            .as_mut()
            .filter(|canvas| canvas.id == id && canvas.place.incarnation_id == incarnation)
        else {
            return false;
        };
        canvas.published = true;
        if let Some(identity) = self.network.identity() {
            canvas.entry.owner_user_id = Some(identity.user_id);
            canvas.entry.host_device_id = Some(identity.device_id);
        }
        self.tell_dosi_canvases();
        true
    }
}
