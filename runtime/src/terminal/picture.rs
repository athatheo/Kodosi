use aws_lc_rs::digest::{SHA256, digest};
use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::{Error, Result, hex::hex, text::Text};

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
const _: () = assert!(
    MOST_MESSAGE_PICTURES as u64 * MOST_KEPT_PICTURE_BYTES < MOST_MESSAGE_PICTURE_BYTES as u64
);

/// The longest side at which an app encodes a picture again before it goes to an agent.
///
/// `None` when the picture goes as it is. `head` holds the picture's first bytes, `width` and
/// `height` its pixels, or 0 when the app cannot read them, and `bytes` its size. The app encodes
/// it upright, without the metadata of the original such as where a photo was taken, as a JPEG of
/// `PICTURE_QUALITY`, or as a PNG when it has transparent parts.
pub fn picture_side(head: &[u8], width: u32, height: u32, bytes: u64) -> Option<u32> {
    let side = width.max(height);
    let kept = PictureFormat::of(head).is_some()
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

/// The pictures of one chat message, as a message takes them.
pub(crate) fn message_pictures(pictures: Vec<Bytes>) -> Result<Vec<Picture>> {
    if pictures.len() > MOST_MESSAGE_PICTURES
        || pictures.iter().map(Bytes::len).sum::<usize>() > MOST_MESSAGE_PICTURE_BYTES
    {
        return Err(Error::Text(too_many_pictures()));
    }
    pictures.into_iter().map(Picture::new).collect()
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
            .map_err(|_| {
                Error::Text(text!(
                    "Kodosi cannot read a picture of this message. Add it again."
                ))
            })?;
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
    fn of(bytes: &[u8]) -> Option<Self> {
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

    #[cfg(feature = "host")]
    const fn extension(self) -> &'static str {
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

    pub(crate) async fn read(path: String) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            use std::io::Read as _;
            let file = std::fs::File::open(&path)?;
            let mut bytes = Vec::new();
            file.take(TERMINAL_PICTURE_MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            Self::new(Bytes::from(bytes))
        })
        .await
        .map_err(|error| Error::Other(format!("The picture could not be read: {error}")))?
    }

    #[cfg(feature = "host")]
    pub(crate) fn name(&self) -> String {
        name(&self.digest, self.format)
    }

    pub(crate) fn sha256(&self) -> String {
        hex(&self.digest)
    }
}

#[cfg(feature = "host")]
pub(crate) fn name(digest: &[u8; 32], format: PictureFormat) -> String {
    format!("picture-{}.{}", hex(&digest[..8]), format.extension())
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
    }
    Ok(path)
}

/// Saves each picture in `folder`, and gives the files that hold the pictures that it saved.
#[cfg(feature = "host")]
pub(crate) fn save_all(folder: &std::path::Path, pictures: &[Picture]) -> Vec<String> {
    pictures
        .iter()
        .filter_map(|picture| {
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

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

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
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        let jpeg = b"\xff\xd8\xff\xe1\0\0Exif\0\0";
        let heic = b"\0\0\0\x18ftypheic\0\0";
        assert_eq!(picture_side(png, 1920, 1080, 900_000), None);
        assert_eq!(
            picture_side(jpeg, 1536, MOST_PICTURE_SIDE, MOST_KEPT_PICTURE_BYTES),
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
            picture_side(jpeg, 3024, 4032, 2_500_000),
            Some(MOST_PICTURE_SIDE)
        );
        assert_eq!(
            picture_side(png, 1600, 1200, MOST_KEPT_PICTURE_BYTES + 1),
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
}
