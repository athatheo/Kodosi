use aws_lc_rs::digest::{SHA256, digest};
use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::{Error, Result, hex::hex, text::Text};

#[cfg(feature = "host")]
mod kept;
mod metadata;

#[cfg(feature = "host")]
pub(crate) use kept::{part as picture_part, read as read_picture};

pub const TERMINAL_PICTURE_MAX_BYTES: usize = 32 * 1024 * 1024;
/// The pictures of one chat message, and their bytes together.
pub const MOST_MESSAGE_PICTURES: usize = 8;
pub const MOST_MESSAGE_PICTURE_BYTES: usize = 32 * 1024 * 1024;
/// The agents' own vision scales a larger picture down before it reads it.
pub const MOST_PICTURE_SIDE: u32 = 2048;
/// Keeps eight pictures well within the bytes of one message.
pub const MOST_KEPT_PICTURE_BYTES: u64 = 3 * 1024 * 1024;
/// Out of 100, for a picture that an app encodes again as a JPEG.
pub const PICTURE_QUALITY: u8 = 80;
/// Enough of a picture's first bytes to reach its pixels past the metadata before them.
pub const PICTURE_HEAD_BYTES: usize = 64 * 1024;
const _: () = assert!(
    MOST_MESSAGE_PICTURES as u64 * MOST_KEPT_PICTURE_BYTES < MOST_MESSAGE_PICTURE_BYTES as u64
);

/// The longest side at which an app encodes a picture again before it goes to an agent.
///
/// `None` when the picture goes as it is, which the runtime then sends without its metadata.
/// `head` holds the picture's first bytes, up to `PICTURE_HEAD_BYTES`, `width` and `height` its
/// pixels, or 0 when the app cannot read them, and `bytes` its size. A picture that its EXIF turns
/// to show it upright goes encoded again. The app encodes it upright, without the metadata
/// of the original such as where a photo was taken, as a JPEG of `PICTURE_QUALITY`, or as a PNG
/// when it has transparent pixels, and smaller until it holds at most `MOST_KEPT_PICTURE_BYTES`.
pub fn picture_side(head: &[u8], width: u32, height: u32, bytes: u64) -> Option<u32> {
    let side = width.max(height);
    let kept = PictureFormat::of(head).is_some_and(|format| !metadata::may_turn(head, format))
        && side <= MOST_PICTURE_SIDE
        && bytes <= MOST_KEPT_PICTURE_BYTES;
    (!kept).then(|| match side {
        0 => MOST_PICTURE_SIDE,
        side => side.min(MOST_PICTURE_SIDE),
    })
}

pub(crate) fn too_many_pictures() -> Text {
    text!(
        "A message takes up to {most} pictures, {megabytes} MB in all.",
        most = MOST_MESSAGE_PICTURES,
        megabytes = MOST_MESSAGE_PICTURE_BYTES >> 20,
    )
}

pub(crate) fn unreadable_picture() -> Text {
    text!("Kodosi cannot read a picture of this message. Add it again.")
}

/// The pictures of one chat message, as a message takes them: without their metadata.
pub(crate) fn message_pictures(pictures: Vec<Bytes>) -> Result<Vec<Picture>> {
    if pictures.len() > MOST_MESSAGE_PICTURES
        || pictures.iter().map(Bytes::len).sum::<usize>() > MOST_MESSAGE_PICTURE_BYTES
    {
        return Err(Error::Text(too_many_pictures()));
    }
    pictures
        .into_iter()
        .map(|bytes| Picture::bare(bytes, unreadable_picture))
        .collect()
}

/// Reads the pictures of one chat message from their files on this computer.
pub(crate) fn read_message_pictures(files: &[String]) -> Result<Vec<Picture>> {
    use std::io::Read as _;
    let mut left = MOST_MESSAGE_PICTURE_BYTES;
    let mut pictures = Vec::with_capacity(files.len());
    for file in files {
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .and_then(|file| file.take(left as u64 + 1).read_to_end(&mut bytes))
            .map_err(|_| Error::Text(unreadable_picture()))?;
        left = left
            .checked_sub(bytes.len())
            .ok_or_else(|| Error::Text(too_many_pictures()))?;
        pictures.push(Bytes::from(bytes));
    }
    message_pictures(pictures)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PictureFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl PictureFormat {
    pub(crate) fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else {
            None
        }
    }

    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }

    #[cfg(feature = "host")]
    pub(crate) const fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }
}

#[derive(Clone)]
pub struct Picture {
    pub bytes: Bytes,
    pub format: PictureFormat,
    pub digest: [u8; 32],
}

impl Picture {
    pub(crate) fn new(bytes: Bytes) -> Result<Self> {
        if bytes.len() > TERMINAL_PICTURE_MAX_BYTES {
            return Err(Error::Text(text!("Kodosi sends pictures up to 32 MB.")));
        }
        let format = PictureFormat::of(&bytes)
            .ok_or_else(|| Error::Text(text!("Kodosi pastes PNG, JPEG, GIF and WebP pictures.")))?;
        let mut sha256 = [0; 32];
        sha256.copy_from_slice(digest(&SHA256, &bytes).as_ref());
        Ok(Self {
            digest: sha256,
            bytes,
            format,
        })
    }

    /// The picture as it leaves this computer for an agent: without its metadata, such as where a
    /// photo was taken. `unreadable` says why not when its structure is broken.
    fn bare(bytes: Bytes, unreadable: fn() -> Text) -> Result<Self> {
        let picture = Self::new(bytes)?;
        metadata::without_metadata(&picture.bytes, picture.format)
            .ok_or_else(|| Error::Text(unreadable()))
            .and_then(|bare| Self::new(bare.into()))
    }

    /// The picture that an agent reported, as its chat keeps it: without its metadata.
    #[cfg(feature = "host")]
    pub(crate) fn reported(bytes: Bytes) -> Result<Self> {
        Self::bare(bytes, || text!("Kodosi cannot read this picture."))
    }

    /// Reads the picture that a person pastes into a terminal.
    pub(crate) async fn read(path: String) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            use std::io::Read as _;
            let file = std::fs::File::open(&path)?;
            let mut bytes = Vec::new();
            file.take(TERMINAL_PICTURE_MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            Self::bare(Bytes::from(bytes), || {
                text!("Kodosi cannot read this picture.")
            })
        })
        .await
        .map_err(|error| Error::Other(format!("The picture could not be read: {error}")))?
    }

    #[cfg(feature = "host")]
    pub(crate) fn name(&self) -> String {
        name(&self.digest, self.format)
    }

    /// Its upright size in pixels, or 0 by 0 when its header does not tell.
    #[cfg(feature = "host")]
    pub(crate) fn size(&self) -> (u32, u32) {
        kept::size_of(&self.bytes).unwrap_or_default()
    }

    pub(crate) fn sha256(&self) -> String {
        hex(&self.digest)
    }
}

#[cfg(feature = "host")]
pub(crate) fn name(digest: &[u8; 32], format: PictureFormat) -> String {
    format!("picture-{}.{}", hex(&digest[..8]), format.extension())
}

/// Whether `name` is the name of a picture's file as `name` makes it, which names no other file.
pub(crate) fn is_picture_name(name: &str) -> bool {
    let Some((hash, extension)) = name
        .strip_prefix("picture-")
        .and_then(|rest| rest.split_once('.'))
    else {
        return false;
    };
    hash.len() == 16
        && hash
            .bytes()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
        && matches!(extension, "png" | "jpg" | "gif" | "webp")
}

/// Whether `file` is there, which it marks as used now, so that a folder of pictures that keeps
/// within its room lets go of it last.
pub(crate) fn mark_used(file: &std::path::Path) -> bool {
    std::fs::File::options()
        .append(true)
        .open(file)
        .and_then(|opened| opened.set_modified(std::time::SystemTime::now()))
        .is_ok()
}

/// Lets go of the files in `folders` that were used least lately until they take at most `most`
/// bytes, but never of `kept`.
pub(crate) fn keep_within(folders: &[std::path::PathBuf], most: u64, kept: &std::path::Path) {
    let mut files = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let metadata = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((metadata.modified().ok()?, metadata.len(), entry.path()))
        })
        .collect::<Vec<_>>();
    let mut total = files.iter().map(|(_, bytes, _)| bytes).sum::<u64>();
    files.sort_unstable_by_key(|(modified, ..)| *modified);
    for (_, bytes, file) in files {
        if total <= most {
            return;
        }
        if file != kept && std::fs::remove_file(&file).is_ok() {
            total -= bytes;
        }
    }
}

/// Uses the short space-free IPC directory on Unix so pasted picture paths rarely need quoting.
#[cfg(feature = "host")]
pub(crate) fn pictures_root(data_root: &std::path::Path) -> std::path::PathBuf {
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&crate::local_host::namespace(data_root)) {
        return folder.join("pictures");
    }
    data_root.join("pictures")
}

#[cfg(feature = "host")]
pub(crate) fn save(folder: &std::path::Path, picture: &Picture) -> Result<std::path::PathBuf> {
    kodosi_os::fs::create_private_dir(folder)?;
    let path = folder.join(picture.name());
    if !path.is_file() {
        kodosi_os::fs::write_private(&path, &picture.bytes)?;
        kept::keep_within(folder, &path);
    }
    Ok(path)
}

/// Saves each picture in `folder` and gives their files, or `None` when one was not saved.
#[cfg(feature = "host")]
pub(crate) fn save_all(folder: &std::path::Path, pictures: &[Picture]) -> Option<Vec<String>> {
    pictures
        .iter()
        .map(|picture| {
            match save(folder, picture).map(|path| path.into_os_string().into_string()) {
                Ok(Ok(file)) => Some(file),
                Ok(Err(_)) => {
                    tracing::warn!("a picture has a path that is not UTF-8");
                    None
                }
                Err(error) => {
                    tracing::warn!(%error, "a picture was not saved");
                    None
                }
            }
        })
        .collect()
}

#[cfg(feature = "host")]
pub(crate) fn paste_text(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if text.contains(char::is_whitespace) {
        format!("\"{text}\"")
    } else {
        text.into_owned()
    }
}

/// Pictures with what cameras and apps keep beside their pixels, such as where a photo was taken.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::{Picture, PictureFormat, metadata};

    /// A photo on its side, with EXIF that turns it upright and says where it was taken.
    pub(crate) const PHOTO: &[u8] = include_bytes!("fixtures/photo.jpg");
    /// A photo with where it was taken in its XMP only.
    pub(crate) const EXPORTED: &[u8] = include_bytes!("fixtures/exported.jpg");
    /// A picture on its side, with EXIF that turns it upright and says where it was taken.
    pub(crate) const LOCATED: &[u8] = include_bytes!("fixtures/located.png");
    /// A picture with where it was taken in its XMP only.
    pub(crate) const SCREENSHOT: &[u8] = include_bytes!("fixtures/screenshot.png");
    /// A GIF with a comment, where it was taken in its XMP, and words after its end.
    pub(crate) const LOCATED_GIF: &[u8] = include_bytes!("fixtures/located.gif");

    /// EXIF that only turns a picture on its side upright.
    const TURNED: &[u8] = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";

    fn has(bytes: &[u8], part: &[u8]) -> bool {
        bytes.windows(part.len()).any(|window| window == part)
    }

    /// Asserts that `sent` holds the pixels of the JPEG or PNG `picture` and turns as it does, and
    /// keeps nothing else of what was beside them.
    pub(crate) fn assert_bare(picture: &[u8], sent: &Picture) {
        let turns = metadata::may_turn(picture, sent.format);
        for metadata in [&b"GPSLatitude"[..], b"iTXt", b"tEXt", b"zTXt"] {
            assert!(!has(&sent.bytes, metadata));
        }
        let (exif, pixels) = match sent.format {
            PictureFormat::Jpeg => {
                let scan = picture
                    .windows(2)
                    .rposition(|marker| marker == [0xff, 0xda])
                    .expect("the pixels");
                (
                    [&b"\xff\xe1\0\x22Exif\0\0"[..], TURNED].concat(),
                    &picture[scan..],
                )
            }
            PictureFormat::Png => {
                let mut at = 8;
                while at < sent.bytes.len() {
                    let length = u32::from_be_bytes(sent.bytes[at..at + 4].try_into().unwrap());
                    let end = at + 12 + length as usize;
                    assert_eq!(
                        metadata::crc32(&sent.bytes[at + 4..end - 4]),
                        u32::from_be_bytes(sent.bytes[end - 4..end].try_into().unwrap()),
                        "each chunk ends with its CRC"
                    );
                    at = end;
                }
                let data = picture
                    .windows(4)
                    .position(|kind| kind == b"IDAT")
                    .expect("the pixels")
                    - 4;
                let length = u32::from_be_bytes(picture[data..data + 4].try_into().unwrap());
                (
                    [&b"\0\0\0\x1aeXIf"[..], TURNED].concat(),
                    &picture[data..data + 12 + length as usize],
                )
            }
            format => panic!("no fixture is a {format:?}"),
        };
        assert!(has(&sent.bytes, pixels));
        let kept = sent
            .bytes
            .windows(4)
            .filter(|kind| [&b"Exif"[..], b"eXIf"].contains(kind))
            .count();
        assert_eq!(
            kept,
            usize::from(turns),
            "EXIF only where it turns the picture"
        );
        assert_eq!(has(&sent.bytes, &exif), turns, "with only its orientation");
    }
}

#[cfg(test)]
mod tests {
    use super::{fixtures::*, *};

    #[cfg(feature = "host")]
    #[test]
    fn a_picture_is_known_by_its_first_bytes_and_named_by_its_content() {
        let png = Picture::new(Bytes::from_static(b"\x89PNG\r\n\x1a\nrest")).unwrap();
        assert_eq!(png.format, PictureFormat::Png);
        assert_eq!(png.name(), format!("picture-{}.png", hex(&png.digest[..8])));
        assert_eq!(
            png.name(),
            Picture::new(Bytes::from_static(b"\x89PNG\r\n\x1a\nrest"))
                .unwrap()
                .name()
        );
        let webp = Picture::new(Bytes::from_static(b"RIFF\0\0\0\0WEBPVP8 ")).unwrap();
        assert_eq!(webp.format, PictureFormat::Webp);
        assert!(Picture::new(Bytes::from_static(b"%PDF-1.7")).is_err());
        assert!(Picture::new(Bytes::from(vec![0xff; TERMINAL_PICTURE_MAX_BYTES + 1])).is_err());
    }

    #[test]
    fn a_picture_goes_as_it_is_only_in_a_format_and_a_size_that_every_agent_reads() {
        let heic = b"\0\0\0\x18ftypheic\0\0";
        assert_eq!(picture_side(SCREENSHOT, 1920, 1080, 900_000), None);
        assert_eq!(
            picture_side(EXPORTED, 1536, MOST_PICTURE_SIDE, MOST_KEPT_PICTURE_BYTES),
            None
        );
        assert_eq!(
            picture_side(heic, 5712, 4284, 3_000_000),
            Some(MOST_PICTURE_SIDE)
        );
        assert_eq!(
            picture_side(heic, 800, 1000, 200_000),
            Some(1000),
            "never larger than it is"
        );
        assert_eq!(
            picture_side(EXPORTED, 3024, 4032, 2_500_000),
            Some(MOST_PICTURE_SIDE)
        );
        assert_eq!(
            picture_side(SCREENSHOT, 1600, 1200, MOST_KEPT_PICTURE_BYTES + 1),
            Some(1600)
        );
        let webp = b"RIFF\0\0\0\0WEBPVP8 ";
        assert_eq!(
            picture_side(webp, 0, 0, 200_000),
            None,
            "an app that cannot read a WebP sends it as it is"
        );
        assert_eq!(picture_side(heic, 0, 0, 200_000), Some(MOST_PICTURE_SIDE));
    }

    #[test]
    fn a_picture_with_exif_goes_encoded_again_so_that_it_arrives_upright() {
        for (picture, width, height) in [(PHOTO, 32, 16), (LOCATED, 16, 8)] {
            assert_eq!(
                picture_side(picture, width, height, picture.len() as u64),
                Some(width)
            );
        }
        let webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x08\0\0\0";
        assert_eq!(picture_side(webp, 64, 64, 2_000), Some(64));
        for (orientation, side) in [(1, None), (8, Some(64))] {
            let tiff = [
                &b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0"[..],
                &[orientation, 0, 0, 0, 0, 0, 0, 0],
            ]
            .concat();
            let mut jpeg = b"\xff\xd8\xff\xe1".to_vec();
            jpeg.extend_from_slice(&u16::try_from(tiff.len() + 8).unwrap().to_be_bytes());
            jpeg.extend_from_slice(b"Exif\0\0");
            jpeg.extend_from_slice(&tiff);
            jpeg.extend_from_slice(b"\xff\xda\0\x08");
            assert_eq!(picture_side(&jpeg, 64, 48, 2_000), side, "{orientation}");
        }
        assert_eq!(
            picture_side(&EXPORTED[..100], 32, 16, EXPORTED.len() as u64),
            Some(32),
            "a head that ends before the pixels cannot tell"
        );
    }

    #[test]
    fn a_picture_reaches_an_agent_without_where_it_was_taken_and_with_its_pixels() {
        let pictures = [PHOTO, EXPORTED, LOCATED, SCREENSHOT];
        let sent = message_pictures(
            pictures
                .iter()
                .map(|&picture| Bytes::from_static(picture))
                .collect(),
        )
        .expect("the pictures");
        for (picture, sent) in pictures.into_iter().zip(&sent) {
            assert_bare(picture, sent);
            assert_eq!(
                message_pictures(vec![sent.bytes.clone()]).expect("the picture")[0].bytes,
                sent.bytes,
                "a picture that left once leaves again as it is"
            );
        }
    }

    #[test]
    fn a_gif_reaches_an_agent_without_its_comments_and_xmp() {
        let [sent] = <[Picture; 1]>::try_from(
            message_pictures(vec![Bytes::from_static(LOCATED_GIF)]).expect("the picture"),
        )
        .ok()
        .expect("one picture");
        let has = |part: &[u8]| sent.bytes.windows(part.len()).any(|window| window == part);
        for metadata in [
            &b"XMP DataXMP"[..],
            b"GPSLatitude",
            b"Cupertino",
            b"37.3349N",
        ] {
            assert!(!has(metadata));
        }
        let image = LOCATED_GIF
            .windows(9)
            .position(|block| block == b"\x2c\0\0\0\0\x10\0\x08\0")
            .expect("the image");
        assert!(has(&LOCATED_GIF[image..image + 32]));
        assert_eq!(sent.bytes.last(), Some(&0x3b));
    }

    #[test]
    fn a_webp_reaches_an_agent_without_its_exif_and_xmp() {
        let chunk = |kind: &[u8], data: &[u8]| {
            let mut chunk = kind.to_vec();
            chunk.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            chunk.extend_from_slice(data);
            if data.len() % 2 == 1 {
                chunk.push(0);
            }
            chunk
        };
        let header = chunk(b"VP8X", &[0x08 | 0x04 | 0x10, 0, 0, 0, 7, 0, 0, 7, 0, 0]);
        let pixels = chunk(b"VP8L", b"pixels");
        let body = [
            header.clone(),
            pixels.clone(),
            chunk(b"EXIF", b"GPS here"),
            chunk(b"XMP ", b"<x:xmpmeta/>"),
        ]
        .concat();
        let mut webp = b"RIFF".to_vec();
        webp.extend_from_slice(&u32::try_from(body.len() + 4).unwrap().to_le_bytes());
        webp.extend_from_slice(b"WEBP");
        webp.extend_from_slice(&body);

        let [sent] =
            <[Picture; 1]>::try_from(message_pictures(vec![webp.into()]).expect("the picture"))
                .ok()
                .expect("one picture");

        let mut flagged = header;
        flagged[8] = 0x10;
        let mut expected = b"RIFF".to_vec();
        expected.extend_from_slice(
            &u32::try_from(4 + flagged.len() + pixels.len())
                .unwrap()
                .to_le_bytes(),
        );
        expected.extend_from_slice(b"WEBP");
        expected.extend_from_slice(&flagged);
        expected.extend_from_slice(&pixels);
        assert_eq!(sent.bytes, expected);
    }
}
