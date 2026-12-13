use std::{
    io::{BufReader, Cursor, Read as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use fast_image_resize::{FilterType, MulDiv, ResizeAlg, ResizeError, ResizeOptions, Resizer};
use image::{
    DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder,
    metadata::Orientation,
};

use super::{MOST_FILE_BYTES, PICTURE_QUALITY};
use crate::{Error, Result};

const MOST_SESSION_BYTES: u64 = 128 * 1024 * 1024;
const MOST_DECODED_BYTES: u64 = 192 * 1024 * 1024;
const SMALL: &str = "small";

// A decoded picture can be large. Allow two previews at once, keeping
// requests for the same content on the same worker slot.
static MAKING: [Mutex<()>; 2] = [const { Mutex::new(()) }; 2];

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

pub(crate) fn small_copy(bytes: &[u8], side: u32) -> Result<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|error| unreadable(&error))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MOST_DECODED_BYTES / 4 {
        return Err(Error::Other(format!(
            "The picture has more pixels than Kodosi decodes: {width} by {height}."
        )));
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = DynamicImage::from_decoder(decoder).map_err(|error| unreadable(&error))?;
    // The preview fits a square, so a quarter turn never changes its scale.
    let mut picture = fit(picture, side)
        .map_err(|error| Error::Other(format!("The picture could not be resized: {error}")))?;
    picture.apply_orientation(orientation);

    let mut copy = Cursor::new(Vec::new());
    if picture.color().has_alpha() {
        let rgba = picture.into_rgba8();
        if rgba.pixels().any(|pixel| pixel.0[3] < u8::MAX) {
            rgba.write_to(&mut copy, ImageFormat::Png)
        } else {
            JpegEncoder::new_with_quality(&mut copy, PICTURE_QUALITY).encode_image(&rgba)
        }
    } else {
        JpegEncoder::new_with_quality(&mut copy, PICTURE_QUALITY).encode_image(&picture.into_rgb8())
    }
    .map_err(|error| unreadable(&error))?;
    Ok(copy.into_inner())
}

fn fit(mut picture: DynamicImage, side: u32) -> std::result::Result<DynamicImage, ResizeError> {
    let longest = picture.width().max(picture.height());
    if longest <= side {
        return Ok(picture);
    }
    let scale = f64::from(side) / f64::from(longest);
    let scaled = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    let mut preview = DynamicImage::new(
        scaled(picture.width()),
        scaled(picture.height()),
        picture.color(),
    );

    // Weight colors by opacity to avoid halos. The decoded original is disposable,
    // so premultiply it in place instead of allocating another full-size buffer.
    let alpha = picture.color().has_alpha().then(MulDiv::new);
    if let Some(alpha) = &alpha {
        alpha.multiply_alpha_inplace(&mut picture)?;
    }
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
        .use_alpha(false);
    Resizer::new().resize(&picture, &mut preview, &options)?;
    if let Some(alpha) = alpha {
        alpha.divide_alpha_inplace(&mut preview)?;
    }
    Ok(preview)
}

fn unreadable(error: &image::ImageError) -> Error {
    Error::Other(format!("The picture could not be decoded: {error}"))
}

fn small_file(folder: &Path, original: PathBuf, name: &str, side: u32) -> Result<PathBuf> {
    let small = folder.join(SMALL).join(name);
    if small.is_file() {
        return Ok(small);
    }
    // Read only the header on a multi-part original. Rotation does not
    // change the longest side. Some clients need even small WebP converted.
    let file = std::fs::File::open(&original).map_err(missing)?;
    let header = ImageReader::new(BufReader::new(file)).with_guessed_format()?;
    if header.format() != Some(ImageFormat::WebP)
        && header
            .into_dimensions()
            .is_ok_and(|(w, h)| w.max(h) <= side)
    {
        return Ok(original);
    }
    let content = name.trim_start_matches("picture-");
    let slot = usize::from(content.bytes().next().unwrap_or_default()) % MAKING.len();
    let _making = MAKING[slot].lock().unwrap_or_else(PoisonError::into_inner);
    if small.is_file() {
        return Ok(small);
    }
    let copy = small_copy(&read(&original)?, side)?;
    kodosi_os::fs::create_private_dir(&folder.join(SMALL))?;
    kodosi_os::fs::write_private(&small, &copy)?;
    keep_within(folder, &small);
    Ok(small)
}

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
        super::mark_used(&file);
    }
    let mut opened = std::fs::File::open(&file).map_err(missing)?;
    let total = opened.metadata()?.len();
    opened.seek(SeekFrom::Start(offset.min(total)))?;
    let mut bytes = Vec::with_capacity(most.min(usize::try_from(total).unwrap_or(most)));
    opened.take(most as u64).read_to_end(&mut bytes)?;
    Ok((bytes, total))
}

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
    fn invisible_colors_do_not_bleed_into_the_edges_of_a_preview() {
        let mut picture = image::RgbaImage::new(2, 1);
        picture.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        picture.put_pixel(1, 0, image::Rgba([0, 0, 255, 0]));
        let mut bytes = Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, ImageFormat::Png)
            .expect("a PNG with a transparent edge");
        let copy = small_copy(bytes.get_ref(), 1).expect("a single pixel");
        let edge = image::load_from_memory(&copy)
            .expect("the preview")
            .into_rgba8();
        assert_eq!(edge.dimensions(), (1, 1));
        let [red, green, blue, alpha] = edge.get_pixel(0, 0).0;
        assert_eq!([red, green, blue], [255, 0, 0]);
        assert!((127..=128).contains(&alpha));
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
