//! Takes the pictures out of what an agent sent, and keeps them as files.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use bytes::Bytes;
use serde_json::{Map, Value, json};

use super::{MOST_TARGET, cut::start_of};
use crate::{
    chat::items::ChatPicture,
    files::{Picture, read_picture, save_picture},
};

pub(super) const KEY: &str = "picture";

// Blocking decoders can outlive the task that asked for a picture. The last user
// removes only the session cache. Keep the directory of files sent to the shell.
pub(super) struct Cache(pub PathBuf);

impl Drop for Cache {
    fn drop(&mut self) {
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let path = std::mem::take(&mut self.0);
            runtime.spawn_blocking(move || {
                if let Err(error) = std::fs::remove_dir_all(path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!(%error, "could not remove a closed chat's pictures");
                }
            });
        }
    }
}

// Keep display names separate from the saved picture keys. A tool can change several kinds of files.
pub(super) fn target<'a>(paths: impl IntoIterator<Item = &'a str>) -> String {
    let names = paths
        .into_iter()
        .map(crate::paths::name)
        .filter(|name| {
            crate::canvas::kind_of(Path::new(name)) == Some(crate::canvas::CanvasKind::Picture)
        })
        .take(8)
        .map(|name| start_of(name, MOST_TARGET))
        .collect::<Vec<_>>()
        .join(", ");
    start_of(&names, MOST_TARGET).to_owned()
}

pub(super) fn take(events: &mut [Value], folder: &Path) {
    for event in events {
        take_in(event, folder);
    }
}

fn take_in(value: &mut Value, folder: &Path) {
    match value {
        Value::Object(fields) => {
            if let Some(Value::String(data)) = fields.get(KEY) {
                let kept = keep_bytes(data, folder);
                fields.insert(KEY.to_owned(), shown(&kept));
            }
            for (key, inner) in fields.iter_mut() {
                if key != KEY {
                    take_in(inner, folder);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                take_in(item, folder);
            }
        }
        _ => {}
    }
}

/// The pictures that are for the person, and those that the agent looked at.
pub(super) fn split(
    pictures: impl Iterator<Item = (bool, ChatPicture)>,
) -> (Vec<ChatPicture>, Vec<ChatPicture>) {
    let (mut for_person, mut looked_at) = (Vec::new(), Vec::new());
    for (alone, picture) in pictures {
        if alone {
            for_person.push(picture);
        } else {
            looked_at.push(picture);
        }
    }
    (for_person, looked_at)
}

pub(super) fn carries(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            matches!(fields.get(KEY), Some(Value::String(_))) || fields.values().any(carries)
        }
        Value::Array(items) => items.iter().any(carries),
        _ => false,
    }
}

pub(super) fn keep_bytes(data: &str, folder: &Path) -> ChatPicture {
    let data = data.split_once(";base64,").map_or(data, |(_, data)| data);
    crate::pipe::BASE64
        .decode(data.trim())
        .ok()
        .map_or_else(ChatPicture::default, |bytes| {
            keep(Bytes::from(bytes), folder)
        })
}

pub(super) fn keep_file(file: &Path, folder: &Path) -> ChatPicture {
    read_picture(file).map_or_else(
        |_| ChatPicture::default(),
        |bytes| keep(Bytes::from(bytes), folder),
    )
}

fn keep(bytes: Bytes, folder: &Path) -> ChatPicture {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| kept(bytes, folder)))
        .unwrap_or_default()
}

fn kept(bytes: Bytes, folder: &Path) -> ChatPicture {
    let Ok(picture) = Picture::reported(bytes) else {
        return ChatPicture::default();
    };
    if let Err(error) = save_picture(folder, &picture) {
        tracing::warn!(%error, "a picture of a chat was not kept");
        return ChatPicture::default();
    }
    let (width, height) = picture.size();
    ChatPicture {
        name: picture.name(),
        width,
        height,
    }
}

pub(super) fn shown(picture: &ChatPicture) -> Value {
    if picture.name.is_empty() {
        return Value::Object(Map::new());
    }
    json!({"name": picture.name, "width": picture.width, "height": picture.height})
}

pub(super) fn named(file: &str) -> ChatPicture {
    let picture = super::mention::picture(file);
    if crate::files::is_picture_name(&picture.name) {
        picture
    } else {
        ChatPicture::default()
    }
}

pub(super) fn of(value: &Value) -> Option<ChatPicture> {
    let kept = value.get(KEY)?;
    let name = kept
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| crate::files::is_picture_name(name))
        .unwrap_or_default();
    let side = |key: &str| {
        kept.get(key)
            .and_then(Value::as_u64)
            .and_then(|side| u32::try_from(side).ok())
            .unwrap_or_default()
    };
    Some(ChatPicture {
        name: name.to_owned(),
        width: side("width"),
        height: side("height"),
    })
}

/// The pictures of these parts. One that was not kept has no name.
pub(super) fn all<'a>(parts: impl Iterator<Item = &'a Value>) -> Vec<ChatPicture> {
    parts.map(|part| of(part).unwrap_or_default()).collect()
}

/// The picture of a file that a person sent. Its name shows it when it was not kept.
pub(super) fn sent(part: &Value) -> ChatPicture {
    let kept = of(part).filter(|kept| !kept.name.is_empty());
    kept.unwrap_or_else(|| named(part["path"].as_str().unwrap_or_default()))
}
