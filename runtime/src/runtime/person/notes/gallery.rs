//! The pictures and drawings on the canvases of a person, which a note can take.

use std::sync::Arc;

use notes::{Artwork, ArtworkRequest, File, MOST_FILE_BYTES, ToView};
use uuid::Uuid;

use crate::runtime::{Runtime, sessions::entry::reachable};
use crate::{
    canvas::{CanvasAnswer, CanvasItem, CanvasKind, CanvasRequest},
    files::PictureFormat,
    pipe::append_part,
    terminal::Board,
};

const MOST_CHOICES: usize = 24;
const MOST_DRAWING_BYTES: usize = 160 * 1024;

pub(super) struct Choice {
    pub(super) artwork: Artwork,
    pub(super) session: Uuid,
    item: CanvasItem,
}

/// How much a note takes of a file that it gets as it is. Of any other picture it gets a small copy.
fn whole(name: &str) -> Option<usize> {
    let svg = name.to_ascii_lowercase().ends_with(".svg");
    svg.then_some(if is_drawing(name) {
        MOST_DRAWING_BYTES
    } else {
        MOST_FILE_BYTES
    })
}

fn fits(item: &CanvasItem) -> bool {
    let most = whole(&item.name).map_or(u64::MAX, |most| most as u64);
    item.kind == CanvasKind::Picture && !item.missing && (1..=most).contains(&item.bytes)
}

/// What a note gets of a picture, if that stays as it was offered. It comes in one part.
async fn read(canvas: Arc<dyn Board>, item: CanvasItem) -> Option<File> {
    let whole = whole(&item.name);
    let read = CanvasRequest::Read {
        preview: whole.is_none(),
        key: item.key,
        revision: item.revision,
        offset: 0,
    };
    let Ok(CanvasAnswer::Part { total, data }) = canvas.ask(read).await else {
        return None;
    };
    let mut bytes = Vec::new();
    append_part(&data, &mut bytes, whole.unwrap_or(MOST_FILE_BYTES)).ok()?;
    if bytes.len() as u64 != total {
        return None;
    }
    let (name, mime) = if whole.is_some() {
        (item.name, "image/svg+xml")
    } else {
        let format = PictureFormat::of(&bytes)?;
        let name = std::path::Path::new(&item.name).with_extension(format.extension());
        (name.to_str()?.to_owned(), format.media_type())
    };
    Some(File {
        name,
        mime: mime.to_owned(),
        size: total,
        data,
    })
}

impl Runtime {
    /// Every picture and drawing that lies on a canvas of the person, the newest first.
    pub(super) fn pictures(&self) -> Vec<Choice> {
        let mut choices = Vec::new();
        let canvases = self.dosi_canvases();
        for entry in self.session_entries().chain(canvases) {
            if !entry.is_owner || (!entry.dosi && entry.hidden) || !reachable(&entry) {
                continue;
            }
            let (Some(canvas), Ok(session)) = (&entry.canvas, Uuid::parse_str(&entry.id)) else {
                continue;
            };
            if self.canvas_target(session).is_err() {
                continue;
            }
            for item in &canvas.items {
                if !fits(item) {
                    continue;
                }
                let revision = format!(
                    "{session}:{}:{}:{}",
                    entry.incarnation_id, item.revision, item.key
                );
                choices.push(Choice {
                    artwork: Artwork {
                        id: crate::hex::sha256_hex(revision.as_bytes()),
                        name: item.name.clone(),
                        source: entry.name.clone(),
                    },
                    session,
                    item: item.clone(),
                });
            }
        }
        choices.sort_by_key(|choice| std::cmp::Reverse(choice.item.changed));
        choices
    }

    pub(super) fn artwork(&mut self, request: ArtworkRequest) {
        let Some(notebook) = self.notes.state() else {
            return;
        };
        let Some(id) = &request.id else {
            let choices = self.pictures().into_iter().take(MOST_CHOICES);
            let gallery = ToView::Gallery {
                to: request.view,
                request: request.request,
                items: choices.map(|choice| choice.artwork).collect(),
            };
            return self.notes.tell(notebook, gallery);
        };
        // Do not open a file by name from a note. Only the exact revision offered
        // by the person's own canvas can cross into Notes.
        let mut choices = self.pictures().into_iter();
        let chosen = choices.find(|choice| choice.artwork.id == *id);
        let reading = chosen.and_then(|choice| self.read_picture(choice));
        let Some(reading) = reading.filter(|_| self.job_capacity().is_ok()) else {
            return self.bring_artwork(notebook, request, None);
        };
        self.spawn_for_person(reading, move |runtime, file| {
            let offered = |choice: Choice| Some(choice.artwork.id) == request.id;
            let file = file.filter(|_| runtime.pictures().into_iter().any(offered));
            runtime.bring_artwork(notebook, request, file);
        });
    }

    /// Brings a picture, while its canvas is in reach.
    pub(super) fn read_picture(
        &self,
        choice: Choice,
    ) -> Option<impl Future<Output = Option<File>> + Send + use<>> {
        Some(read(self.canvas_target(choice.session).ok()?, choice.item))
    }

    /// What of these files a note can take from a canvas, a drawing before a picture and the newest first. Nothing
    /// is known of a canvas that is not in reach.
    pub(super) fn picture_of(&self, canvas: Uuid, shown: &[String]) -> Option<Option<Choice>> {
        let id = canvas.to_string();
        let canvases = self.dosi_canvases();
        let mut entries = self.session_entries().chain(canvases);
        entries.find(|entry| entry.id == id && entry.canvas.is_some())?;
        let pictures = self.pictures().into_iter();
        let there =
            pictures.filter(|choice| choice.session == canvas && shown.contains(&choice.item.key));
        Some(there.min_by_key(|choice| !is_drawing(&choice.artwork.name)))
    }

    fn bring_artwork(&self, notebook: u64, request: ArtworkRequest, file: Option<File>) {
        let artwork = ToView::Artwork {
            to: request.view,
            request: request.request,
            file,
        };
        self.notes.tell(notebook, artwork);
    }
}

/// A sketch whose paths a note can take in. Another picture goes in as it is.
fn is_drawing(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".ink.svg")
}
