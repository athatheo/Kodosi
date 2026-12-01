//! What viewers' input and pointer pictures need alike on every system.

use stream::viewer::{Input, KeyAction, MouseAction};

/// Letting go of what a viewer holds goes through even while the person at the computer uses it.
pub(crate) const fn lets_go(input: &Input) -> bool {
    matches!(
        input,
        Input::Mouse {
            action: MouseAction::Release,
            ..
        } | Input::Key {
            action: KeyAction::Up,
            ..
        }
    )
}

/// Keys that change what the others do rather than type.
pub(crate) fn is_modifier(code: &str) -> bool {
    matches!(
        code,
        "ShiftLeft"
            | "ShiftRight"
            | "ControlLeft"
            | "ControlRight"
            | "AltLeft"
            | "AltRight"
            | "MetaLeft"
            | "MetaRight"
            | "CapsLock"
            | "Fn"
    )
}

pub(crate) fn single(text: &str) -> Option<char> {
    let mut characters = text.chars();
    characters.next().filter(|_| characters.next().is_none())
}

/// Text that a key types, rather than a control character such as Enter's.
#[cfg(any(target_os = "linux", windows))]
pub(crate) fn typed(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

/// A pointer picture whose rows hold straight red, green, blue and alpha, as a PNG.
#[cfg(any(target_os = "linux", windows))]
pub(crate) fn png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}
