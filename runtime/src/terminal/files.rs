//! Files that a person sends to a session: pasted or dropped into its terminal, added to a message
//! of its chat, or added to its canvas. A file goes to the session's computer as it is, under its
//! own name, and a pasted picture under a name that its content gives it.

use std::path::{Path, PathBuf};

use aws_lc_rs::digest::{SHA256, digest};
use bytes::Bytes;

use super::picture::{Picture, message_picture, unreadable_picture};
use crate::{Error, Result, hex::hex, text::Text};

pub const MOST_FILE_BYTES: usize = 32 * 1024 * 1024;
/// The files that one paste into a terminal takes.
pub const MOST_PASTED_FILES: usize = 8;
/// The files of one chat message, pictures among them, and their bytes together.
pub const MOST_MESSAGE_FILES: usize = 8;
pub const MOST_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
/// The bytes of a name that most file systems take.
const MOST_NAME_BYTES: usize = 255;
/// Where more files of one name are kept, as `notes 2.txt` after `notes.txt`.
const MOST_NUMBER: u32 = 999;
/// Characters that a name of a file cannot hold on at least one system that Kodosi runs on.
const NOT_IN_NAMES: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// A file on its way to a session's computer.
#[derive(Clone)]
pub struct SentFile {
    pub bytes: Bytes,
    pub name: String,
    pub digest: [u8; 32],
}

pub(crate) fn too_large() -> Text {
    text!(
        "Kodosi sends files up to {megabytes} MB.",
        megabytes = MOST_FILE_BYTES >> 20
    )
}

pub(crate) fn too_many_files() -> Text {
    text!(
        "A message takes up to {most} files, {megabytes} MB in all.",
        most = MOST_MESSAGE_FILES,
        megabytes = MOST_MESSAGE_BYTES >> 20,
    )
}

fn unreadable(name: &str) -> Text {
    text!("Kodosi cannot read {name}.", name = name)
}

impl SentFile {
    pub(crate) fn new(bytes: Bytes, name: String) -> Result<Self> {
        if bytes.len() > MOST_FILE_BYTES {
            return Err(Error::Text(too_large()));
        }
        if !is_file_name(&name) {
            return Err(Error::Invalid(format!("{name:?} is no name of a file.")));
        }
        let mut sha256 = [0; 32];
        sha256.copy_from_slice(digest(&SHA256, &bytes).as_ref());
        Ok(Self {
            bytes,
            name,
            digest: sha256,
        })
    }

    /// Reads a file of this computer as it is, under its own name.
    pub(crate) async fn read(path: PathBuf) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            use std::io::Read as _;
            let name = name_of(&path);
            if path.is_dir() {
                return Err(Error::Text(text!(
                    "{name} is a folder. Send the files in it.",
                    name = name
                )));
            }
            let mut bytes = Vec::new();
            std::fs::File::open(&path)
                .and_then(|file| {
                    file.take(MOST_FILE_BYTES as u64 + 1)
                        .read_to_end(&mut bytes)
                })
                .map_err(|_| Error::Text(unreadable(&name)))?;
            Self::new(Bytes::from(bytes), name)
        })
        .await
        .map_err(|error| Error::Other(format!("The file could not be read: {error}")))?
    }

    pub(crate) fn sha256(&self) -> String {
        hex(&self.digest)
    }
}

/// What a person pastes into a terminal: a picture, which goes to the session's computer, or files
/// of this computer, which go there only when the session runs on another computer.
pub(crate) enum Paste {
    Picture(Picture),
    Files(Vec<PathBuf>),
}

/// What a person's chat message brings beside its words: pictures, which agents see as pictures,
/// and other files as they are.
#[derive(Clone, Default)]
pub(crate) struct Attached {
    pub(crate) pictures: Vec<Picture>,
    pub(crate) files: Vec<SentFile>,
}

impl Attached {
    /// The pictures without their metadata and the files under their names, as many and as large
    /// as a message takes them.
    pub(crate) fn new(pictures: Vec<Bytes>, files: Vec<(String, Bytes)>) -> Result<Self> {
        let bytes = pictures
            .iter()
            .chain(files.iter().map(|(_, bytes)| bytes))
            .map(Bytes::len)
            .sum::<usize>();
        if pictures.len() + files.len() > MOST_MESSAGE_FILES || bytes > MOST_MESSAGE_BYTES {
            return Err(Error::Text(too_many_files()));
        }
        Ok(Self {
            pictures: pictures
                .into_iter()
                .map(message_picture)
                .collect::<Result<_>>()?,
            files: files
                .into_iter()
                .map(|(name, bytes)| SentFile::new(bytes, name))
                .collect::<Result<_>>()?,
        })
    }

    /// Reads the pictures and the files of a message from their files on this computer.
    pub(crate) fn read(pictures: &[String], files: &[String]) -> Result<Self> {
        use std::io::Read as _;
        let mut left = MOST_MESSAGE_BYTES;
        let mut read = |path: &str, unreadable: Text| {
            let mut bytes = Vec::new();
            std::fs::File::open(path)
                .and_then(|file| file.take(left as u64 + 1).read_to_end(&mut bytes))
                .map_err(|_| Error::Text(unreadable))?;
            left = left
                .checked_sub(bytes.len())
                .ok_or_else(|| Error::Text(too_many_files()))?;
            Ok(Bytes::from(bytes))
        };
        let pictures = pictures
            .iter()
            .map(|path| read(path, unreadable_picture()))
            .collect::<Result<_>>()?;
        let files = files
            .iter()
            .map(|path| {
                let name = name_of(Path::new(path));
                let bytes = read(path, unreadable(&name))?;
                Ok((name, bytes))
            })
            .collect::<Result<_>>()?;
        Self::new(pictures, files)
    }
}

pub(crate) fn is_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MOST_NAME_BYTES
        && !matches!(name, "." | "..")
        && !name.ends_with(['.', ' '])
        && !name.contains(NOT_IN_NAMES)
        && !name.chars().any(char::is_control)
}

/// The name that the file at `path` keeps on the session's computer: its own, with each character
/// that a system does not take in a name as `_`.
pub(crate) fn name_of(path: &Path) -> String {
    let own = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let mut name: String = own
        .chars()
        .map(|character| {
            if NOT_IN_NAMES.contains(&character) || character.is_control() {
                '_'
            } else {
                character
            }
        })
        .collect();
    while name.len() > MOST_NAME_BYTES {
        name.pop();
    }
    let name = name.trim_end_matches(['.', ' ']);
    if is_file_name(name) {
        name.to_owned()
    } else {
        "file".to_owned()
    }
}

/// `name`, or the name of its `number`th file, as `notes 2.txt`.
pub(crate) fn numbered(name: &str, number: u32) -> String {
    match name.rsplit_once('.') {
        _ if number == 1 => name.to_owned(),
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} {number}.{extension}"),
        _ => format!("{name} {number}"),
    }
}

pub(crate) fn numbers() -> std::ops::RangeInclusive<u32> {
    1..=MOST_NUMBER
}

/// The folder of the files that people sent to the sessions of this computer. On Unix it is in the
/// short IPC directory, whose paths rarely need quotes when a terminal gets them.
#[cfg(feature = "host")]
pub(crate) fn files_root(data_root: &Path) -> PathBuf {
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&crate::local_host::namespace(data_root)) {
        return folder.join("files");
    }
    data_root.join("files")
}

/// Keeps `file` in the private `folder` and gives its path there: under its own name, else under
/// the first numbered name that is free, unless a file of these names holds the same bytes.
#[cfg(feature = "host")]
pub(crate) fn keep(folder: &Path, file: &SentFile) -> Result<PathBuf> {
    kodosi_os::fs::create_private_dir(folder)?;
    for number in numbers() {
        let path = folder.join(numbered(&file.name, number));
        if holds(&path, file.bytes.len() as u64, &file.digest) {
            return Ok(path);
        }
        match kodosi_os::fs::write_private_new(&path, &file.bytes) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(Error::Text(text!(
        "Kodosi keeps no more files named {name}.",
        name = &file.name
    )))
}

/// The file of `folder` that `keep` gave a file of `name`, `size` and `digest`, if it is there.
#[cfg(feature = "host")]
pub(crate) fn kept(folder: &Path, name: &str, size: u64, digest: &[u8; 32]) -> Option<PathBuf> {
    numbers()
        .map(|number| folder.join(numbered(name, number)))
        .take_while(|path| path.is_file())
        .find(|path| holds(path, size, digest))
}

#[cfg(feature = "host")]
fn holds(path: &Path, size: u64, sha256: &[u8; 32]) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == size)
        && std::fs::read(path).is_ok_and(|bytes| digest(&SHA256, &bytes).as_ref() == sha256)
}

/// The words that a shell of this computer reads as each of `paths`, one after the other.
#[cfg(feature = "host")]
pub(crate) fn paste_text<'a>(paths: impl IntoIterator<Item = &'a Path>) -> String {
    paths
        .into_iter()
        .map(|path| quoted(&path.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(feature = "host")]
fn quoted(path: &str) -> String {
    let plain = |character: char| {
        character.is_ascii_alphanumeric()
            || "/._-+,@%=".contains(character)
            || (cfg!(windows) && ":\\".contains(character))
    };
    if !path.is_empty() && path.chars().all(plain) {
        path.to_owned()
    } else if cfg!(windows) {
        format!("\"{path}\"")
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_its_own_name_where_every_system_takes_it() {
        for (path, name) in [
            ("/Users/me/Downloads/report 2026.pdf", "report 2026.pdf"),
            ("/tmp/what?: a <plan>.md", "what__ a _plan_.md"),
            ("/tmp/notes.", "notes"),
            ("/", "file"),
        ] {
            assert_eq!(name_of(Path::new(path)), name, "{path}");
            assert!(is_file_name(&name_of(Path::new(path))));
        }
        let long = format!("/tmp/{}.txt", "é".repeat(200));
        assert!(name_of(Path::new(&long)).len() <= MOST_NAME_BYTES);
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_file_is_kept_once_and_a_file_of_the_same_name_beside_it() {
        let root = tempfile::tempdir().unwrap();
        let folder = kodosi_os::fs::canonicalize(root.path())
            .unwrap()
            .join("session");
        let file = |bytes: &'static [u8]| {
            SentFile::new(Bytes::from_static(bytes), "notes.txt".to_owned()).unwrap()
        };
        let first = keep(&folder, &file(b"first")).unwrap();
        assert_eq!(first, folder.join("notes.txt"));
        assert_eq!(keep(&folder, &file(b"first")).unwrap(), first);
        let second = file(b"second");
        assert_eq!(keep(&folder, &second).unwrap(), folder.join("notes 2.txt"));
        assert_eq!(
            std::fs::read(folder.join("notes 2.txt")).unwrap(),
            b"second"
        );
        assert_eq!(
            kept(&folder, "notes.txt", 6, &second.digest),
            Some(folder.join("notes 2.txt"))
        );
        assert_eq!(kept(&folder, "notes.txt", 5, &file(b"third").digest), None);
    }

    #[cfg(all(feature = "host", unix))]
    #[test]
    fn a_path_goes_to_a_shell_in_quotes_only_when_it_needs_them() {
        let paths = [
            Path::new("/tmp/kodosi-501-a/files/1/report.pdf"),
            Path::new("/tmp/My Report.pdf"),
            Path::new("/tmp/it's $HOME.txt"),
        ];
        assert_eq!(
            paste_text(paths),
            r#"/tmp/kodosi-501-a/files/1/report.pdf '/tmp/My Report.pdf' '/tmp/it'\''s $HOME.txt'"#
        );
    }
}
