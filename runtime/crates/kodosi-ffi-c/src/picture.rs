use std::panic::AssertUnwindSafe;

use kodosi_runtime::terminal;

use crate::instance::payload;

/// How an app sends a picture to an agent with a chat message, by the rule of every app.
///
/// `head` holds the picture's first bytes, up to `KODOSI_PICTURE_HEAD_BYTES`, `width` and `height`
/// its pixels, or 0 when the app cannot read them, and `length` its bytes. Returns 0 when the
/// picture goes as it is, or else the longest side in pixels at which the app encodes it again:
/// upright, without the metadata of the original, as a JPEG of `KODOSI_PICTURE_QUALITY`, or as a
/// PNG when it has transparent pixels, and smaller until it holds `KODOSI_PICTURE_MAX_BYTES`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_picture_side(
    head: *const u8,
    head_length: usize,
    width: u32,
    height: u32,
    length: u64,
) -> u32 {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let head = unsafe { payload(head, head_length) }.unwrap_or_default();
        terminal::picture_side(head, width, height, length).unwrap_or(0)
    }))
    .unwrap_or(terminal::MOST_PICTURE_SIDE)
}
