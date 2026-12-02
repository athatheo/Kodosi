//! Files that a person sends to a session: pasted or dropped into its terminal, added to a message
//! of its chat, or added to its canvas. A file goes to the session's computer as it is, under its
//! own name, and a pasted picture under a name that its content gives it.

use std::path::{Path, PathBuf};

use aws_lc_rs::digest::{SHA256, digest};
use bytes::Bytes;

use super::picture::{Picture, message_picture, unreadable_picture};
use crate::{Error, Result, hex::hex, text::Text};

pub const MOST_FILE_BYTES: usize = 32 * 1024 * 1024;
/// The files that one paste sends to a session of another computer.
pub const MOST_PASTED_FILES: usize = 8;
/// The paths that one paste types into a session of this computer.
pub const MOST_PASTED_PATHS: usize = 1024;
/// The files of one chat message, pictures among them, and their bytes together.
pub const MOST_MESSAGE_FILES: usize = 8;
pub const MOST_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
/// The bytes of a name that most file systems take.
const MOST_NAME_BYTES: usize = 255;
/// Where more files of one name are kept, as `notes 2.txt` after `notes.txt`.
#[cfg(feature = "host")]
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

pub(super) fn unreadable(name: &str) -> Text {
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

    /// Reads a file of this computer under its own name: as it is when `bare` is false, and else
    /// as it leaves the computer for a terminal or an agent of another, a picture without its
    /// metadata such as where a photo was taken.
    pub(crate) async fn read(path: PathBuf, bare: bool) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            let file = Self::new(read_sent(&path, MOST_FILE_BYTES)?, name_of(&path))?;
            if bare { file.bare() } else { Ok(file) }
        })
        .await
        .map_err(|error| Error::Other(format!("The file could not be read: {error}")))?
    }

    pub(crate) fn sha256(&self) -> String {
        hex(&self.digest)
    }
}

/// The bytes of the file at `path`, at most `most` of them and one more, which tells that the file
/// holds more.
pub(super) fn read_most(path: &Path, most: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(most as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The bytes of the file at `path` that a person sends, at most `most` of them and one more.
fn read_sent(path: &Path, most: usize) -> Result<Bytes> {
    if path.is_dir() {
        return Err(Error::Text(text!(
            "{name} is a folder. Send the files in it.",
            name = name_of(path)
        )));
    }
    read_most(path, most)
        .map(Bytes::from)
        .map_err(|_| Error::Text(unreadable(&name_of(path))))
}

/// Fails as reading a file fails when one of `paths` is not there, so that a paste into a session
/// of this computer does not type a path that leads nowhere, and when one has a character that a
/// terminal drops from a paste, which would type another path.
#[cfg(feature = "host")]
pub(crate) async fn all_there(paths: Vec<PathBuf>) -> Result<()> {
    tokio::task::spawn_blocking(move || {
        for path in &paths {
            if path.to_string_lossy().contains(char::is_control) {
                return Err(Error::Text(text!(
                    "Kodosi cannot type the path of {name}, which has a line break or a tab in it. Rename it and paste it again.",
                    name = name_of(path)
                )));
            }
            if !path.exists() {
                return Err(Error::Text(unreadable(&name_of(path))));
            }
        }
        Ok(())
    })
    .await
    .map_err(|error| Error::Other(format!("The files could not be found: {error}")))?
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
                .map(|(name, bytes)| SentFile::new(bytes, name).and_then(SentFile::bare))
                .collect::<Result<_>>()?,
        })
    }

    /// Reads the pictures and the files of a message from their files on this computer.
    pub(crate) fn read(pictures: &[String], files: &[String]) -> Result<Self> {
        let mut left = MOST_MESSAGE_BYTES;
        let mut read = |path: &Path, picture: bool| {
            let bytes = if picture {
                read_most(path, left)
                    .map(Bytes::from)
                    .map_err(|_| Error::Text(unreadable_picture()))?
            } else {
                read_sent(path, left)?
            };
            left = left
                .checked_sub(bytes.len())
                .ok_or_else(|| Error::Text(too_many_files()))?;
            Ok(bytes)
        };
        let pictures = pictures
            .iter()
            .map(|path| read(Path::new(path), true))
            .collect::<Result<_>>()?;
        let files = files
            .iter()
            .map(|path| Ok((name_of(Path::new(path)), read(Path::new(path), false)?)))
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
    let own = path.file_name().unwrap_or_default().to_string_lossy();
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
#[cfg(feature = "host")]
pub(crate) fn numbered(name: &str, number: u32) -> String {
    match name.rsplit_once('.') {
        _ if number == 1 => name.to_owned(),
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} {number}.{extension}"),
        _ => format!("{name} {number}"),
    }
}

#[cfg(feature = "host")]
pub(crate) fn numbers() -> std::ops::RangeInclusive<u32> {
    1..=MOST_NUMBER
}

/// The folder of the files that people sent to the sessions of this computer, which outlives
/// restarts of the computer as the sessions do.
#[cfg(feature = "host")]
pub(crate) fn files_root(data_root: &Path) -> PathBuf {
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
        if std::fs::symlink_metadata(&path).is_ok() {
            continue;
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

/// The words that the session's `shell`, named as `agents::shell_name` names it, reads as each of
/// `paths`, one after the other. PowerShell and cmd get each path in their quotes, since they read
/// `$` and `%` in a word. Every other program gets it as Ghostty types the path of a file that a
/// person drops on it, which agents know: escaped with backslashes on Unix, and in double quotes on
/// Windows.
#[cfg(feature = "host")]
pub(crate) fn paste_text<'a>(shell: &str, paths: impl IntoIterator<Item = &'a Path>) -> String {
    paths
        .into_iter()
        .map(|path| escaped(shell, &path.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(feature = "host")]
fn escaped(shell: &str, path: &str) -> String {
    let plain = path
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "._-:\\/".contains(character));
    match shell {
        _ if plain => return path.to_owned(),
        "pwsh" | "powershell" | "cmd" => return crate::agents::quote_part(shell, path),
        _ if cfg!(windows) => return format!("\"{path}\""),
        _ => {}
    }
    let mut escaped = String::with_capacity(path.len());
    for character in path.chars() {
        if "\\ ()[]{}<>\"'`!#$&;|*?".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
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
    fn a_path_goes_to_a_shell_as_ghostty_escapes_a_dropped_file() {
        let paths = [
            Path::new("/Users/me/Library/Application Support/kodosi/files/1/report.pdf"),
            Path::new("/tmp/it's $HOME (1).txt"),
            Path::new("/tmp/plain-name_2.md"),
        ];
        assert_eq!(
            paste_text("zsh", paths),
            [
                r"/Users/me/Library/Application\ Support/kodosi/files/1/report.pdf",
                r"/tmp/it\'s\ \$HOME\ \(1\).txt",
                "/tmp/plain-name_2.md",
            ]
            .join(" ")
        );
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_path_reaches_powershell_and_cmd_as_they_take_it_without_running_it() {
        let invoice = Path::new(r"C:\Users\me\invoice$(Start-Process calc) ’24.pdf");
        assert_eq!(
            paste_text("pwsh", [invoice]),
            r"'C:\Users\me\invoice$(Start-Process calc) ’’24.pdf'"
        );
        assert_eq!(
            paste_text("cmd", [Path::new(r"C:\Users\me\a b.txt")]),
            r#""C:\Users\me\a b.txt""#
        );
        let plain = Path::new(r"C:\Users\me\plain-name_2.md");
        assert_eq!(paste_text("powershell", [plain]), plain.to_string_lossy());
    }
}
