//! The pictures that a session keeps in its folder: their sizes, their small copies, and the room
//! that they take together.

use std::{
    io::{Cursor, Read as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use image::{
    DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder,
    imageops::FilterType, metadata::Orientation,
};

use super::{MOST_FILE_BYTES, PICTURE_QUALITY};
use crate::{Error, Result};

/// The bytes of the pictures that one session keeps, with their small copies, before it lets go
/// of those that it used least lately.
const MOST_SESSION_BYTES: u64 = 128 * 1024 * 1024;
/// The pixels of one picture that Kodosi decodes, so that a picture that claims a huge size never
/// takes the computer's memory.
const MOST_DECODED_BYTES: u64 = 192 * 1024 * 1024;
const SMALL: &str = "small";

/// One small copy at a time, so that making them never takes more than one core of the computer
/// that runs the session.
static MAKING: Mutex<()> = Mutex::new(());

/// The upright size in pixels of the picture in `bytes`, from its header alone.
pub(crate) fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (width, height) = decoder.dimensions();
    let turned = matches!(
        decoder.orientation(),
        Ok(Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH)
    );
    Some(if turned {
        (height, width)
    } else {
        (width, height)
    })
}

/// A copy of the picture in `bytes` at most `side` pixels on its longer side, upright and without
/// metadata: a JPEG, or a PNG when some of its pixels show through.
pub(crate) fn small_copy(bytes: &[u8], side: u32) -> Result<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|error| unreadable(&error))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) * 4 > MOST_DECODED_BYTES {
        return Err(Error::Other(format!(
            "The picture has more pixels than Kodosi decodes: {width} by {height}."
        )));
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| unreadable(&error))?;
    picture.apply_orientation(orientation);
    let small = if picture.width().max(picture.height()) > side {
        picture.resize(side, side, FilterType::Triangle)
    } else {
        picture
    };
    let mut copy = Cursor::new(Vec::new());
    let see_through =
        small.color().has_alpha() && small.to_rgba8().pixels().any(|pixel| pixel.0[3] < u8::MAX);
    if see_through {
        small.to_rgba8().write_to(&mut copy, ImageFormat::Png)
    } else {
        JpegEncoder::new_with_quality(&mut copy, PICTURE_QUALITY).encode_image(&small.to_rgb8())
    }
    .map_err(|error| unreadable(&error))?;
    Ok(copy.into_inner())
}

fn unreadable(error: &image::ImageError) -> Error {
    Error::Other(format!("The picture could not be decoded: {error}"))
}

/// The file of the small copy in `folder` of the picture `name` in `original`, at most `side`
/// pixels on its longer side, which it makes once: the picture's own file when it is that small
/// already.
fn small_file(folder: &Path, original: PathBuf, name: &str, side: u32) -> Result<PathBuf> {
    let small = folder.join(SMALL).join(name);
    if used(&small) {
        return Ok(small);
    }
    let bytes = read(&original)?;
    // Some views decode no WebP, so even a small one gets a copy that every view decodes.
    let everywhere = super::PictureFormat::of(&bytes) != Some(super::PictureFormat::Webp);
    if everywhere && size_of(&bytes).is_some_and(|(width, height)| width.max(height) <= side) {
        return Ok(original);
    }
    let _making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
    if used(&small) {
        return Ok(small);
    }
    let copy = small_copy(&bytes, side)?;
    kodosi_os::fs::create_private_dir(&folder.join(SMALL))?;
    kodosi_os::fs::write_private(&small, &copy)?;
    keep_within(folder, &small);
    Ok(small)
}

/// The bytes of the picture `name` from `offset`, at most `most` of them, and how many it has in
/// all; with `small`, of its copy at most that many pixels on its longer side. `folder` keeps the
/// chat's pictures and their copies, and `sent`, the files that people sent the session, keeps a
/// picture that a person pasted or sent, which `folder` has no copy of. The first part marks the
/// picture as used now, so that the session keeps it longer.
pub(crate) fn part(
    folder: &Path,
    sent: Option<&Path>,
    name: &str,
    small: Option<u32>,
    offset: u64,
    most: usize,
) -> Result<(Vec<u8>, u64)> {
    use std::io::{Seek as _, SeekFrom};
    if !super::is_picture_name(name) {
        return Err(Error::NotFound);
    }
    let original = std::iter::once(folder)
        .chain(sent)
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
        .unwrap_or_else(|| folder.join(name));
    let file = match small {
        Some(side) => small_file(folder, original, name, side)?,
        None => original,
    };
    if offset == 0 {
        used(&file);
    }
    let mut opened = std::fs::File::open(&file).map_err(missing)?;
    let total = opened.metadata()?.len();
    opened.seek(SeekFrom::Start(offset.min(total)))?;
    let mut bytes = Vec::with_capacity(most.min(usize::try_from(total).unwrap_or(most)));
    opened.take(most as u64).read_to_end(&mut bytes)?;
    Ok((bytes, total))
}

/// The bytes of the picture in `file`, up to the most that a picture has.
pub(crate) fn read(file: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .map_err(missing)?
        .take(MOST_FILE_BYTES as u64)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn missing(error: std::io::Error) -> Error {
    match error.kind() {
        std::io::ErrorKind::NotFound => Error::NotFound,
        _ => Error::Io(error),
    }
}

/// Whether the kept `file` is there, which it marks as used now, so that the session keeps it
/// longer.
fn used(file: &Path) -> bool {
    super::mark_used(file)
}

/// Lets go of the pictures and copies in `folder` that were used least lately until they take at
/// most `MOST_SESSION_BYTES`, but never of `kept`.
pub(crate) fn keep_within(folder: &Path, kept: &Path) {
    super::keep_within(
        &[folder.to_path_buf(), folder.join(SMALL)],
        MOST_SESSION_BYTES,
        kept,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::picture::fixtures::PHOTO;

    fn png(width: u32, height: u32, see_through: bool) -> Vec<u8> {
        let mut picture =
            image::RgbaImage::from_pixel(width, height, image::Rgba([40, 90, 200, 255]));
        if see_through {
            picture.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        }
        let mut bytes = Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, ImageFormat::Png)
            .expect("a PNG");
        bytes.into_inner()
    }

    #[test]
    fn a_photo_on_its_side_has_its_upright_size_and_its_small_copy_stands_upright() {
        let (width, height) = size_of(PHOTO).expect("its size");
        let whole = small_copy(PHOTO, width.max(height)).expect("an upright copy");
        assert_eq!(size_of(&whole), Some((width, height)));
        assert!(
            whole.starts_with(&[0xff, 0xd8, 0xff]),
            "an opaque copy is a JPEG"
        );
        let small = small_copy(PHOTO, 8).expect("a small copy");
        let (small_width, small_height) = size_of(&small).expect("the copy's size");
        assert_eq!(small_width.max(small_height), 8);
        assert_eq!(small_width > small_height, width > height);
    }

    #[test]
    fn a_picture_that_shows_through_stays_a_png_and_a_small_one_is_its_own_copy() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
        let large = png(1200, 600, true);
        std::fs::write(folder.join("picture-0a1b2c3d4e5f6a7b.png"), &large).expect("saved");
        let copy = small_file(
            &folder,
            folder.join("picture-0a1b2c3d4e5f6a7b.png"),
            "picture-0a1b2c3d4e5f6a7b.png",
            512,
        )
        .expect("a copy");
        let bytes = std::fs::read(&copy).expect("the copy");
        assert!(bytes.starts_with(b"\x89PNG"));
        assert_eq!(size_of(&bytes), Some((512, 256)));
        let (first, total) = part(
            &folder,
            None,
            "picture-0a1b2c3d4e5f6a7b.png",
            Some(512),
            0,
            10,
        )
        .expect("a part");
        let (rest, _) = part(
            &folder,
            None,
            "picture-0a1b2c3d4e5f6a7b.png",
            Some(512),
            10,
            usize::MAX,
        )
        .expect("rest");
        assert_eq!([first, rest].concat(), bytes);
        assert_eq!(total, bytes.len() as u64);

        let little = png(300, 200, false);
        std::fs::write(folder.join("picture-1a1b2c3d4e5f6a7b.png"), &little).expect("saved");
        assert_eq!(
            small_file(
                &folder,
                folder.join("picture-1a1b2c3d4e5f6a7b.png"),
                "picture-1a1b2c3d4e5f6a7b.png",
                512
            )
            .expect("itself"),
            folder.join("picture-1a1b2c3d4e5f6a7b.png")
        );
        assert!(matches!(
            part(
                &folder,
                None,
                "picture-2a1b2c3d4e5f6a7b.png",
                Some(512),
                0,
                10
            ),
            Err(Error::NotFound)
        ));
    }

    #[test]
    fn a_small_webp_gets_a_copy_that_every_view_decodes() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
        let mut webp = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(120, 80, image::Rgba([40, 90, 200, 255]))
            .write_to(&mut webp, ImageFormat::WebP)
            .expect("a WebP");
        std::fs::write(
            folder.join("picture-3a1b2c3d4e5f6a7b.webp"),
            webp.into_inner(),
        )
        .expect("saved");
        let copy = small_file(
            &folder,
            folder.join("picture-3a1b2c3d4e5f6a7b.webp"),
            "picture-3a1b2c3d4e5f6a7b.webp",
            512,
        )
        .expect("a copy");
        let bytes = std::fs::read(&copy).expect("the copy");
        assert!(bytes.starts_with(&[0xff, 0xd8, 0xff]), "a JPEG");
        assert_eq!(size_of(&bytes), Some((120, 80)), "never larger than it is");
    }

    #[test]
    fn a_picture_that_claims_more_pixels_than_kodosi_decodes_has_no_small_copy() {
        let mut huge = png(1, 1, false);
        huge[16..24].copy_from_slice(&[0, 0, 0x80, 0, 0, 0, 0x80, 0]);
        let checked = super::super::metadata::crc32(&huge[12..29]);
        huge[29..33].copy_from_slice(&checked.to_be_bytes());
        assert_eq!(size_of(&huge), Some((0x8000, 0x8000)));
        let Err(Error::Other(why)) = small_copy(&huge, 512) else {
            panic!("a picture past the limit has no copy");
        };
        assert!(why.contains("more pixels"), "{why}");
    }
}
