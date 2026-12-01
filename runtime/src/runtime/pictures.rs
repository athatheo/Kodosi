//! The pictures of chats that this device shows. The runtime fetches each through its chat's pipe
//! from the session's computer once, part by part, and keeps its file in a folder of its own that
//! keeps within its room and empties when the runtime starts.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use base64::Engine as _;
use serde_json::json;
use tokio::time::Instant;
use uuid::Uuid;

use super::{Completion, Runtime};
use crate::{
    Command, Error, Result,
    chat::ChatRequest,
    protocol::parse_id,
    terminal::{PictureFormat, PicturePart, TERMINAL_PICTURE_MAX_BYTES},
};

const FOLDER: &str = "chat-pictures";
/// The bytes of the pictures that this device keeps for its chats, before it lets go of those that
/// it showed least lately.
const MOST_KEPT_BYTES: u64 = 256 * 1024 * 1024;
/// The pictures that come at once, fewer than a chat serves one viewer at once; others wait for
/// their turn.
const MOST_COMING: usize = 6;
/// How long a picture may wait for its next part before it fails.
const PATIENCE: Duration = Duration::from_secs(30);
/// The file name of a small copy starts with this, apart from the picture itself.
const SMALL: &str = "small-";

#[derive(Clone, PartialEq, Eq, Hash)]
struct Wanted {
    pipe: Uuid,
    name: String,
    small: bool,
}

/// Pictures on their way to this device, with the commands that wait for them.
pub(super) struct Coming {
    /// Where this device keeps the pictures that came.
    folder: PathBuf,
    pictures: HashMap<Wanted, Fetch>,
    asked: u64,
}

impl Coming {
    pub(super) fn new(data_root: &Path) -> Self {
        Self {
            folder: folder(data_root),
            pictures: HashMap::new(),
            asked: 0,
        }
    }
}

struct Fetch {
    waiting: Vec<Command>,
    bytes: Vec<u8>,
    /// The attempt of the pipe that carries the request, once it went.
    attempt: Option<Uuid>,
    /// The order in which the pictures were wanted.
    order: u64,
    until: Instant,
}

impl Runtime {
    /// Answers `command` with the file of a picture of a chat on this device, which comes from the
    /// session's computer when this device does not keep it yet.
    pub(super) fn fetch_picture(&mut self, command: &Command) -> Result<()> {
        let Command::ChatPicture {
            pipe, name, small, ..
        } = command
        else {
            return Err(Error::Invalid("expected a picture of a chat".to_owned()));
        };
        let pipe = parse_id(pipe)?;
        if !self.is_chat(pipe) {
            return Err(Error::NotFound);
        }
        if let Some(file) = kept(&self.coming.folder, name, *small) {
            self.picture_answered(vec![command.clone()], &Ok(file));
            return Ok(());
        }
        let wanted = Wanted {
            pipe,
            name: name.clone(),
            small: *small,
        };
        self.coming.asked += 1;
        let order = self.coming.asked;
        self.coming
            .pictures
            .entry(wanted)
            .or_insert_with(|| Fetch {
                waiting: Vec::new(),
                bytes: Vec::new(),
                attempt: None,
                order,
                until: Instant::now() + PATIENCE,
            })
            .waiting
            .push(command.clone());
        self.ask_for_pictures();
        Ok(())
    }

    /// Asks the chats for the first parts of the pictures that wait for their turn.
    fn ask_for_pictures(&mut self) {
        let mut coming = self
            .coming
            .pictures
            .values()
            .filter(|fetch| fetch.attempt.is_some())
            .count();
        let mut next = self
            .coming
            .pictures
            .iter()
            .filter(|(_, fetch)| fetch.attempt.is_none())
            .map(|(wanted, fetch)| (fetch.order, wanted.clone()))
            .collect::<Vec<_>>();
        next.sort_unstable_by_key(|(order, _)| *order);
        for (_, wanted) in next {
            if coming >= MOST_COMING {
                return;
            }
            if let Some(attempt) = self.ask_for_part(&wanted, 0) {
                if let Some(fetch) = self.coming.pictures.get_mut(&wanted) {
                    fetch.attempt = Some(attempt);
                    fetch.until = Instant::now() + PATIENCE;
                }
                coming += 1;
            }
        }
    }

    fn ask_for_part(&self, wanted: &Wanted, offset: u64) -> Option<Uuid> {
        let request = ChatRequest::Picture {
            name: wanted.name.clone(),
            small: wanted.small,
            offset,
        };
        self.tell_chat(wanted.pipe, serde_json::to_vec(&request).ok()?)
    }

    /// Takes the `part` of a picture that the chat of `pipe` gave through `attempt`.
    pub(super) fn picture_arrived(&mut self, pipe: Uuid, attempt: Option<Uuid>, part: PicturePart) {
        let wanted = Wanted {
            pipe,
            name: part.name,
            small: part.small,
        };
        let Some(fetch) = self.coming.pictures.get_mut(&wanted) else {
            return;
        };
        if attempt.is_none() || fetch.attempt != attempt || part.offset != fetch.bytes.len() as u64
        {
            return;
        }
        let data = base64::engine::general_purpose::STANDARD
            .decode(part.data)
            .ok()
            .filter(|data| {
                part.total > 0
                    && part.total <= TERMINAL_PICTURE_MAX_BYTES as u64
                    && (!data.is_empty() || part.offset == part.total)
                    && part.offset + data.len() as u64 <= part.total
            });
        let Some(data) = data else {
            self.picture_failed(&wanted);
            return;
        };
        fetch.bytes.extend_from_slice(&data);
        fetch.until = Instant::now() + PATIENCE;
        let have = fetch.bytes.len() as u64;
        if have < part.total {
            if self.ask_for_part(&wanted, have).is_none() {
                self.picture_failed(&wanted);
            }
            return;
        }
        let Some(fetch) = self.coming.pictures.remove(&wanted) else {
            return;
        };
        let folder = self.coming.folder.clone();
        let (name, small, bytes, waiting) = (wanted.name, wanted.small, fetch.bytes, fetch.waiting);
        self.spawn(async move {
            let file = tokio::task::spawn_blocking(move || keep(&folder, &name, small, &bytes))
                .await
                .unwrap_or_else(|error| {
                    Err(Error::Other(format!("The picture was not kept: {error}")))
                });
            Completion::ChatPicture {
                commands: waiting,
                file,
            }
        });
        self.ask_for_pictures();
    }

    fn picture_failed(&mut self, wanted: &Wanted) {
        if let Some(fetch) = self.coming.pictures.remove(wanted) {
            self.picture_answered(fetch.waiting, &Err(gone()));
        }
        self.ask_for_pictures();
    }

    /// Answers each of `commands` with the file of their picture, or with why there is none.
    pub(super) fn picture_answered(&self, commands: Vec<Command>, file: &Result<PathBuf>) {
        for command in commands {
            match file {
                Ok(file) => {
                    let mut value = super::answer(&command, Ok(()));
                    value["file"] = json!(file);
                    self.emit(value);
                }
                Err(error) => self.error(&command, error),
            }
        }
    }

    /// Fails the pictures whose pipe broke or that waited too long for their next part, and asks
    /// for those whose turn came.
    pub(super) fn expire_pictures(&mut self) {
        if self.coming.pictures.is_empty() {
            return;
        }
        let now = Instant::now();
        let lost = self
            .coming
            .pictures
            .iter()
            .filter(|(wanted, fetch)| {
                fetch.until <= now
                    || fetch
                        .attempt
                        .is_some_and(|attempt| !self.carries(wanted.pipe, attempt))
                    || !self.is_chat(wanted.pipe)
            })
            .map(|(wanted, _)| wanted.clone())
            .collect::<Vec<_>>();
        for wanted in &lost {
            self.picture_failed(wanted);
        }
        self.ask_for_pictures();
    }
}

fn gone() -> Error {
    Error::Text(text!("This picture is no longer available."))
}

fn folder(data_root: &Path) -> PathBuf {
    data_root.join(FOLDER)
}

/// Empties the folder of the pictures that this device kept for its chats.
pub(super) async fn forget_all(data_root: &Path) {
    let folder = folder(data_root);
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await);
}

fn file_name(name: &str, small: bool, format: PictureFormat) -> Option<String> {
    let stem = name.rsplit_once('.')?.0;
    Some(format!(
        "{}{stem}.{}",
        if small { SMALL } else { "" },
        format.extension()
    ))
}

/// The file of the picture `name`, or of its small copy, that this device keeps, which it marks as
/// shown now.
fn kept(folder: &Path, name: &str, small: bool) -> Option<PathBuf> {
    [
        PictureFormat::Jpeg,
        PictureFormat::Png,
        PictureFormat::Gif,
        PictureFormat::Webp,
    ]
    .into_iter()
    .filter_map(|format| file_name(name, small, format))
    .map(|file| folder.join(file))
    .find(|file| crate::terminal::mark_used(file))
}

/// Keeps the `bytes` of the picture `name`, or of its small copy, in `folder`. A whole picture's
/// bytes must have the content that its name tells.
fn keep(folder: &Path, name: &str, small: bool, bytes: &[u8]) -> Result<PathBuf> {
    let format = PictureFormat::of(bytes).ok_or_else(gone)?;
    if !small && !names(name, bytes) {
        return Err(gone());
    }
    let file = folder.join(file_name(name, small, format).ok_or_else(gone)?);
    kodosi_os::fs::create_private_dir(folder)?;
    kodosi_os::fs::write_private(&file, bytes)?;
    crate::terminal::keep_within(&[folder.to_path_buf()], MOST_KEPT_BYTES, &file);
    Ok(file)
}

/// Whether `name` is the name that the session's computer gives to a picture of `bytes`.
fn names(name: &str, bytes: &[u8]) -> bool {
    let digest = crate::hex::sha256_hex(bytes);
    name.strip_prefix("picture-")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(hash, _)| digest.starts_with(hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIXEL: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82";

    #[test]
    fn a_device_keeps_a_whole_picture_only_with_the_content_that_its_name_tells() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
        let name = format!("picture-{}.png", &crate::hex::sha256_hex(PIXEL)[..16]);
        let file = keep(&folder, &name, false, PIXEL).expect("kept");
        assert_eq!(kept(&folder, &name, false), Some(file));
        assert_eq!(
            kept(&folder, &name, true),
            None,
            "the small copy is its own file"
        );
        assert!(keep(&folder, "picture-0a1b2c3d4e5f6a7b.png", false, PIXEL).is_err());
        assert!(keep(&folder, &name, true, b"not a picture").is_err());
    }
}
