//! What cameras and apps keep in a picture beside its pixels: where a photo was taken, the device,
//! names and dates. A picture that goes to an agent keeps none of it, only the EXIF orientation that
//! turns it upright.

use super::PictureFormat;

const JPEG_START_OF_SCAN: u8 = 0xda;
const JPEG_END: u8 = 0xd9;
/// EXIF and XMP.
const JPEG_APP1: u8 = 0xe1;
/// IPTC, in Photoshop's resources.
const JPEG_APP13: u8 = 0xed;
const JPEG_COMMENT: u8 = 0xfe;
const PNG_METADATA: [&[u8; 4]; 4] = [b"eXIf", b"tEXt", b"iTXt", b"zTXt"];
const GIF_EXTENSION: u8 = 0x21;
const GIF_IMAGE: u8 = 0x2c;
const GIF_END: u8 = 0x3b;
const GIF_COMMENT: u8 = 0xfe;
const GIF_APPLICATION: u8 = 0xff;
/// The applications whose blocks in a GIF only make it loop.
const GIF_LOOPS: [&[u8]; 2] = [b"NETSCAPE2.0", b"ANIMEXTS1.0"];
const EXIF_ORIENTATION: u16 = 0x0112;
const TIFF_SHORT: u16 = 3;
const WEBP_EXIF: u8 = 0x08;
const WEBP_XMP: u8 = 0x04;

/// Whether the first bytes of a picture hold EXIF that turns the picture to show it upright, or end
/// before its pixels, so that they cannot tell.
pub(super) fn may_turn(head: &[u8], format: PictureFormat) -> bool {
    match format {
        PictureFormat::Jpeg => jpeg_may_turn(head),
        PictureFormat::Png => png_may_turn(head),
        PictureFormat::Webp => match head.get(12..16) {
            Some(b"VP8X") => head.get(20).is_none_or(|flags| flags & WEBP_EXIF != 0),
            Some(_) => false,
            None => true,
        },
        PictureFormat::Gif => false,
    }
}

/// The picture without its metadata, but for an orientation that turns it, and without anything
/// after its end, or `None` when its structure is broken.
pub(super) fn without_metadata(bytes: &[u8], format: PictureFormat) -> Option<Vec<u8>> {
    match format {
        PictureFormat::Jpeg => bare_jpeg(bytes),
        PictureFormat::Png => bare_png(bytes),
        PictureFormat::Webp => bare_webp(bytes),
        PictureFormat::Gif => bare_gif(bytes),
    }
}

fn jpeg_may_turn(head: &[u8]) -> bool {
    let mut at = 2;
    loop {
        let Some(marker) = jpeg_marker(head, &mut at) else {
            return true;
        };
        match marker {
            JPEG_START_OF_SCAN | JPEG_END => return false,
            marker if stands_alone(marker) => continue,
            _ => {}
        }
        let Some(length) = jpeg_length(head, at) else {
            return true;
        };
        if marker == JPEG_APP1 {
            match head.get(at + 2..at + 8) {
                Some(b"Exif\0\0") => {
                    let end = (at + length).min(head.len());
                    return turns(head.get(at + 8..end).unwrap_or_default());
                }
                None => return true,
                Some(_) => {}
            }
        }
        at += length;
    }
}

fn bare_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut bare = Vec::with_capacity(bytes.len());
    bare.extend_from_slice(bytes.get(..2)?);
    let mut at = 2;
    loop {
        let marker = jpeg_marker(bytes, &mut at)?;
        if marker == JPEG_END || stands_alone(marker) {
            bare.extend_from_slice(&[0xff, marker]);
            if marker == JPEG_END {
                return Some(bare);
            }
            continue;
        }
        let end = at.checked_add(jpeg_length(bytes, at)?)?;
        let segment = bytes.get(at..end)?;
        match marker {
            JPEG_APP1 => {
                if let Some(exif) = segment
                    .get(2..)
                    .and_then(|data| data.strip_prefix(b"Exif\0\0"))
                    .and_then(turning_exif)
                {
                    bare.extend_from_slice(&[0xff, JPEG_APP1]);
                    bare.extend_from_slice(&u16::try_from(2 + 6 + exif.len()).ok()?.to_be_bytes());
                    bare.extend_from_slice(b"Exif\0\0");
                    bare.extend_from_slice(&exif);
                }
            }
            JPEG_APP13 | JPEG_COMMENT => {}
            _ => {
                bare.extend_from_slice(&[0xff, marker]);
                bare.extend_from_slice(segment);
            }
        }
        at = end;
        if marker == JPEG_START_OF_SCAN {
            let scanned = scan_end(bytes, at);
            bare.extend_from_slice(&bytes[at..scanned]);
            if scanned == bytes.len() {
                return Some(bare);
            }
            at = scanned;
        }
    }
}

/// The marker at `at`, after the fill bytes before it, and moves `at` past it.
fn jpeg_marker(bytes: &[u8], at: &mut usize) -> Option<u8> {
    if *bytes.get(*at)? != 0xff {
        return None;
    }
    while *bytes.get(*at)? == 0xff {
        *at += 1;
    }
    let marker = bytes[*at];
    *at += 1;
    Some(marker)
}

/// The length of the segment at `at`, which counts its own two bytes.
fn jpeg_length(bytes: &[u8], at: usize) -> Option<usize> {
    let length = usize::from(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    (length >= 2).then_some(length)
}

/// The restarts and the temporary marker have no length.
const fn stands_alone(marker: u8) -> bool {
    matches!(marker, 0x01 | 0xd0..=0xd7)
}

/// Where the coded pixels that start at `at` end: at the first marker in them that is no escaped
/// 0xFF and no restart.
fn scan_end(bytes: &[u8], mut at: usize) -> usize {
    while let Some(found) = bytes[at..].iter().position(|&byte| byte == 0xff) {
        let mark = at + found;
        match bytes.get(mark + 1) {
            None => break,
            Some(0x00 | 0xd0..=0xd7) => at = mark + 2,
            Some(0xff) => at = mark + 1,
            Some(_) => return mark,
        }
    }
    bytes.len()
}

fn png_may_turn(head: &[u8]) -> bool {
    let mut at = 8;
    while let Some((kind, end)) = png_chunk(head, at) {
        match kind {
            b"eXIf" => {
                return turns(
                    head.get(at + 8..(end - 4).min(head.len()))
                        .unwrap_or_default(),
                );
            }
            b"IDAT" | b"IEND" => return false,
            _ => at = end,
        }
    }
    true
}

/// Whether the orientation of EXIF turns its picture, or the EXIF cannot say that it does not.
fn turns(tiff: &[u8]) -> bool {
    orientation(tiff) != Some(1)
}

/// The orientation of the picture of EXIF, 1 when it is upright.
fn orientation(tiff: &[u8]) -> Option<u16> {
    let big = match tiff.get(..4)? {
        [b'M', b'M', 0, 42] => true,
        [b'I', b'I', 42, 0] => false,
        _ => return None,
    };
    let half = |at: usize| -> Option<u16> {
        let bytes = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    };
    let word = |at: usize| -> Option<u32> {
        let bytes = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    let directory = usize::try_from(word(4)?).ok()?;
    for entry in 0..usize::from(half(directory)?) {
        let at = directory.checked_add(2 + entry * 12)?;
        if half(at)? == EXIF_ORIENTATION {
            return half(at + 8);
        }
    }
    Some(1)
}

/// EXIF with only the orientation of `tiff`, when that turns its picture.
fn turning_exif(tiff: &[u8]) -> Option<[u8; 26]> {
    let turn = orientation(tiff).filter(|turn| (2..=8).contains(turn))?;
    let mut exif = [0; 26];
    exif[..8].copy_from_slice(b"MM\0*\0\0\0\x08");
    exif[8..10].copy_from_slice(&1_u16.to_be_bytes());
    exif[10..12].copy_from_slice(&EXIF_ORIENTATION.to_be_bytes());
    exif[12..14].copy_from_slice(&TIFF_SHORT.to_be_bytes());
    exif[14..18].copy_from_slice(&1_u32.to_be_bytes());
    exif[18..20].copy_from_slice(&turn.to_be_bytes());
    Some(exif)
}

fn bare_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut bare = Vec::with_capacity(bytes.len());
    bare.extend_from_slice(bytes.get(..8)?);
    let mut at = 8;
    while at < bytes.len() {
        let (kind, end) = png_chunk(bytes, at)?;
        if kind == b"eXIf" {
            if let Some(exif) = turning_exif(bytes.get(at + 8..end - 4)?) {
                let chunk = [&b"eXIf"[..], &exif].concat();
                bare.extend_from_slice(&u32::try_from(exif.len()).ok()?.to_be_bytes());
                bare.extend_from_slice(&chunk);
                bare.extend_from_slice(&crc32(&chunk).to_be_bytes());
            }
        } else if !PNG_METADATA.contains(&kind) {
            bare.extend_from_slice(bytes.get(at..end)?);
        }
        if kind == b"IEND" {
            break;
        }
        at = end;
    }
    Some(bare)
}

/// The CRC-32 that ends a PNG chunk, of its kind and data.
pub(super) fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// The kind of the chunk at `at`, and where it ends.
fn png_chunk(bytes: &[u8], at: usize) -> Option<(&[u8; 4], usize)> {
    let header = bytes.get(at..at.checked_add(8)?)?;
    let length = usize::try_from(u32::from_be_bytes(header[..4].try_into().ok()?)).ok()?;
    Some((
        header[4..].try_into().ok()?,
        at.checked_add(12)?.checked_add(length)?,
    ))
}

fn bare_webp(bytes: &[u8]) -> Option<Vec<u8>> {
    let riff = usize::try_from(u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?)).ok()?;
    let end = riff.checked_add(8)?.min(bytes.len());
    let mut bare = Vec::with_capacity(end);
    bare.extend_from_slice(bytes.get(..12)?);
    let mut turned = false;
    let mut at = 12;
    while at < end {
        let header = bytes.get(at..at.checked_add(8)?)?;
        let size = usize::try_from(u32::from_le_bytes(header[4..].try_into().ok()?)).ok()?;
        let next = at
            .checked_add(8)?
            .checked_add(size)?
            .checked_add(size & 1)?;
        let chunk = bytes.get(at..next.min(end))?;
        match &header[..4] {
            b"EXIF" => {
                let data = chunk.get(8..).unwrap_or_default();
                if let Some(exif) = turning_exif(data.strip_prefix(b"Exif\0\0").unwrap_or(data)) {
                    bare.extend_from_slice(b"EXIF");
                    bare.extend_from_slice(&u32::try_from(exif.len()).ok()?.to_le_bytes());
                    bare.extend_from_slice(&exif);
                    turned = true;
                }
            }
            b"XMP " => {}
            b"VP8X" => {
                let flags = bare.len() + 8;
                bare.extend_from_slice(chunk);
                *bare.get_mut(flags)? &= !(WEBP_EXIF | WEBP_XMP);
            }
            _ => bare.extend_from_slice(chunk),
        }
        at = next;
    }
    if turned && bare.get(12..16) == Some(&b"VP8X"[..]) {
        *bare.get_mut(20)? |= WEBP_EXIF;
    }
    let riff = u32::try_from(bare.len() - 8).ok()?;
    bare[4..8].copy_from_slice(&riff.to_le_bytes());
    Some(bare)
}

fn bare_gif(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut at = 13 + gif_colors(*bytes.get(10)?);
    let mut bare = Vec::with_capacity(bytes.len());
    bare.extend_from_slice(bytes.get(..at)?);
    while let Some(&block) = bytes.get(at) {
        let end = match block {
            GIF_END => break,
            GIF_EXTENSION => gif_blocks_end(bytes, at + 2)?,
            GIF_IMAGE => gif_blocks_end(bytes, at + 11 + gif_colors(*bytes.get(at + 9)?))?,
            _ => return None,
        };
        let kept = match (block, bytes.get(at + 1)) {
            (GIF_EXTENSION, Some(&GIF_COMMENT)) => false,
            (GIF_EXTENSION, Some(&GIF_APPLICATION)) => bytes
                .get(at + 3..at + 14)
                .is_some_and(|application| GIF_LOOPS.contains(&application)),
            _ => true,
        };
        if kept {
            bare.extend_from_slice(bytes.get(at..end)?);
        }
        at = end;
    }
    bare.push(GIF_END);
    Some(bare)
}

/// The bytes of the color table that the flags of a GIF or of its image announce.
const fn gif_colors(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 0x07) + 1)
    }
}

/// Where the data blocks that start at `at` end, past the empty block that ends them.
fn gif_blocks_end(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let size = usize::from(*bytes.get(at)?);
        at += 1 + size;
        if size == 0 {
            return Some(at);
        }
    }
}
