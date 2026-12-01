//! The pictures that agents report beside their events. The session's computer keeps each once it
//! arrives, and the events then carry its name and size in place of its bytes.

use std::path::Path;

use base64::Engine as _;
use bytes::Bytes;
use serde_json::{Map, Value, json};

use super::ChatPicture;
use crate::terminal::{Picture, read_picture, save_picture};

/// The key under which an event carries a picture: its bytes in base64, or in a `data:` address,
/// as an agent's link reports it, and its name and size once the host keeps it.
pub(super) const KEY: &str = "picture";

/// Keeps each picture that `events` carry under `KEY` in `folder`, and puts its name and size in
/// place of its bytes: nothing but an empty object for a picture that Kodosi cannot read.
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

/// Whether some object in `value` carries a picture that the host has not kept yet.
pub(super) fn carries(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            matches!(fields.get(KEY), Some(Value::String(_))) || fields.values().any(carries)
        }
        Value::Array(items) => items.iter().any(carries),
        _ => false,
    }
}

/// Keeps the picture whose bytes `data` holds in base64, or in a `data:` address, in `folder`.
pub(super) fn keep_bytes(data: &str, folder: &Path) -> ChatPicture {
    let data = data.split_once(";base64,").map_or(data, |(_, data)| data);
    base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .ok()
        .map_or_else(ChatPicture::default, |bytes| {
            keep(Bytes::from(bytes), folder)
        })
}

/// Keeps the picture in `file` on this computer in `folder`, without changing `file`.
pub(super) fn keep_file(file: &Path, folder: &Path) -> ChatPicture {
    read_picture(file).map_or_else(
        |_| ChatPicture::default(),
        |bytes| keep(Bytes::from(bytes), folder),
    )
}

/// Keeps the picture in `bytes`; a picture whose bytes break a parser shows as one without bytes,
/// and the event that carries it still reaches the chat.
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

/// The name and size of `picture` as an event carries them under `KEY`.
pub(super) fn shown(picture: &ChatPicture) -> Value {
    if picture.name.is_empty() {
        return Value::Object(Map::new());
    }
    json!({"name": picture.name, "width": picture.width, "height": picture.height})
}

/// The picture that Kodosi keeps in `file`, by its name, whose size the chat knows; nothing but a
/// picture without bytes for any other file.
pub(super) fn named(file: &str) -> ChatPicture {
    let picture = super::mention::picture(file);
    if crate::terminal::is_picture_name(&picture.name) {
        picture
    } else {
        ChatPicture::default()
    }
}

/// The picture that `value` carries under `KEY`, once the host kept it.
pub(super) fn of(value: &Value) -> Option<ChatPicture> {
    let kept = value.get(KEY)?;
    let name = kept
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| crate::terminal::is_picture_name(name))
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

#[cfg(test)]
mod tests {
    use super::*;

    const PIXEL: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82";

    #[test]
    fn an_event_keeps_its_pictures_on_the_computer_and_names_them_with_their_size() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
        let data = base64::engine::general_purpose::STANDARD.encode(PIXEL);
        let mut events = vec![json!({
            "k": "row",
            "content": [
                {"type": "image", "picture": data},
                {"type": "image", "picture": format!("data:image/png;base64,{data}")},
                {"type": "image", "picture": "not a picture"},
            ],
        })];
        assert!(carries(&events[0]));

        take(&mut events, &folder);

        assert!(!carries(&events[0]));
        let pictures = events[0]["content"]
            .as_array()
            .expect("the blocks")
            .iter()
            .map(|block| of(block).expect("a picture"))
            .collect::<Vec<_>>();
        assert_eq!(
            pictures[0], pictures[1],
            "the same bytes are the same picture"
        );
        assert_eq!((pictures[0].width, pictures[0].height), (1, 1));
        assert!(folder.join(&pictures[0].name).is_file());
        assert_eq!(pictures[2], ChatPicture::default());
    }
}
