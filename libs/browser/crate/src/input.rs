use serde::Serialize;
use serde_json::{Value, json};

use stream::viewer::{
    Input, KeyAction, MouseAction, MouseButton, Pressed,
    modifier::{CONTROL, META, SHIFT},
};

use crate::devtools::{Answer, Devtools};

const MOUSE: &str = "Input.dispatchMouseEvent";
const KEY: &str = "Input.dispatchKeyEvent";

/// The mouse and the keyboard of a window, which belong to one page at a time.
#[derive(Default)]
pub(crate) struct Device {
    session: Option<String>,
    pressed: Pressed,
    /// The page has not taken the last click yet.
    pub(crate) answer: Option<Answer>,
}

impl Device {
    pub(crate) fn idle(&self) -> bool {
        self.pressed.idle()
    }

    pub(crate) fn dragging(&self) -> bool {
        self.pressed.dragging()
    }

    /// Send input to this page. Ignore an end event without a matching start.
    pub(crate) fn send(&mut self, tools: &Devtools, session: String, event: Input) -> bool {
        if self.session.as_ref().is_some_and(|old| old != &session) {
            self.interrupt(tools);
        }
        if !self.pressed.accept(&event) {
            return false;
        }
        self.play(tools, &session, event);
        self.session = (!self.idle()).then_some(session);
        true
    }

    /// Release held input outside the page to avoid a click or drop.
    pub(crate) fn interrupt(&mut self, tools: &Devtools) {
        let Some(session) = self.session.take() else {
            return;
        };
        for mut event in std::mem::take(&mut self.pressed).released() {
            if let Input::Mouse { x, y, clicks, .. } = &mut event {
                tools.send("Input.cancelDragging", &json!({}), Some(&session));
                (*x, *y, *clicks) = (-1., -1., 0);
                let away =
                    json!({"type":"mouseMoved", "x": *x, "y": *y, "button":"none", "buttons":0});
                tools.send(MOUSE, &away, Some(&session));
            }
            self.play(tools, &session, event);
        }
    }

    fn play(&mut self, tools: &Devtools, session: &str, event: Input) {
        let mac = cfg!(target_os = "macos");
        let session = Some(session);
        match event {
            Input::Mouse {
                action,
                x,
                y,
                button,
                clicks,
                delta_x,
                delta_y,
                modifiers,
            } => {
                let kind = match action {
                    MouseAction::Press => "mousePressed",
                    MouseAction::Release => "mouseReleased",
                    MouseAction::Move => "mouseMoved",
                    MouseAction::Wheel => "mouseWheel",
                };
                let (button, held) = match button {
                    MouseButton::None => ("none", 0),
                    MouseButton::Left => ("left", 1),
                    MouseButton::Right => ("right", 2),
                    MouseButton::Middle => ("middle", 4),
                };
                let released = action == MouseAction::Release;
                let params = Mouse {
                    kind,
                    x,
                    y,
                    button,
                    buttons: if released { 0 } else { held },
                    click_count: clicks,
                    delta_x,
                    delta_y,
                    modifiers: host_modifiers(modifiers, mac),
                };
                if action == MouseAction::Move {
                    tools.send(MOUSE, &params, session);
                } else {
                    self.answer = Some(tools.request(MOUSE, &params, session));
                }
            }
            Input::Key {
                action,
                key,
                code,
                text,
                modifiers,
            } => {
                let params = key_event(action, &key, &code, text.as_deref(), modifiers, mac);
                tools.send(KEY, &params, session);
            }
            Input::Text { text } => {
                tools.send("Input.insertText", &json!({ "text": text }), session)
            }
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Mouse {
    #[serde(rename = "type")]
    kind: &'static str,
    x: f64,
    y: f64,
    button: &'static str,
    buttons: u8,
    click_count: u8,
    delta_x: f64,
    delta_y: f64,
    modifiers: u8,
}

const SEARCH: &str = "https://www.google.com/search?q=";

pub(crate) fn address(typed: &str) -> String {
    let typed = typed.trim();
    if typed.contains("://") || typed.starts_with("about:") || typed.starts_with("data:") {
        return typed.to_owned();
    }
    let host = typed.split(['/', '?', '#']).next().unwrap_or_default();
    if typed.contains(char::is_whitespace) || host.is_empty() || host.contains('@') {
        return search(typed);
    }
    let (name, port) = if host.starts_with('[') {
        let name = host
            .split(']')
            .next()
            .map_or_default(|name| format!("{name}]"));
        (name, false)
    } else if let Some((name, port)) = host.rsplit_once(':') {
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return search(typed);
        }
        (name.to_owned(), !port.is_empty())
    } else {
        (host.to_owned(), false)
    };
    let name = name.to_ascii_lowercase();
    let last = name.rsplit('.').next().unwrap_or_default();
    let local = matches!(last, "localhost" | "local")
        || name.starts_with('[')
        || name.parse::<std::net::Ipv4Addr>().is_ok()
        || (!name.contains('.') && port);
    if local {
        return format!("http://{typed}");
    }
    let domain = name.contains('.') && last.len() >= 2 && last.chars().all(char::is_alphabetic);
    if domain {
        format!("https://{typed}")
    } else {
        search(typed)
    }
}

fn search(words: &str) -> String {
    use std::fmt::Write as _;

    let mut address = SEARCH.to_owned();
    for byte in words.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                address.push(char::from(byte));
            }
            b' ' => address.push('+'),
            _ => drop(write!(address, "%{byte:02X}")),
        }
    }
    address
}

fn host_modifiers(modifiers: u8, mac: bool) -> u8 {
    if mac || modifiers & META == 0 {
        modifiers
    } else {
        (modifiers & !META) | CONTROL
    }
}

fn key_event(
    action: KeyAction,
    key: &str,
    code: &str,
    text: Option<&str>,
    modifiers: u8,
    mac: bool,
) -> Value {
    let (key, code) = if !mac && key == "Meta" {
        let side = if code == "MetaRight" {
            "ControlRight"
        } else {
            "ControlLeft"
        };
        ("Control", side)
    } else {
        (key, code)
    };
    let down = action == KeyAction::Down;
    let text = text.or_else(|| (key == "Enter" && down).then_some("\r"));
    let mut value = json!({
        "type": if down { "keyDown" } else { "keyUp" },
        "key": key,
        "code": code,
        "windowsVirtualKeyCode": windows_key(key, code),
        "modifiers": host_modifiers(modifiers, mac),
    });
    if let Some(text) = text {
        value["text"] = json!(text);
    }
    if mac
        && down
        && let Some(command) = editing_command(key, modifiers)
    {
        value["commands"] = json!([command]);
    }
    value
}

/// What Windows calls the key at this place, which pages read as `event.keyCode`.
fn windows_key(key: &str, code: &str) -> u16 {
    let last = code.bytes().next_back().map_or(0, u16::from);
    match code {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" | "NumpadEnter" => 13,
        "ShiftLeft" | "ShiftRight" => 16,
        "ControlLeft" | "ControlRight" => 17,
        "AltLeft" | "AltRight" => 18,
        "CapsLock" => 20,
        "Escape" => 27,
        "Space" => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Insert" => 45,
        "Delete" => 46,
        "MetaLeft" => 91,
        "MetaRight" => 92,
        "NumpadMultiply" => 106,
        "NumpadAdd" => 107,
        "NumpadSubtract" => 109,
        "NumpadDecimal" => 110,
        "NumpadDivide" => 111,
        "NumLock" if key == "Clear" => 12,
        "NumLock" => 144,
        "Semicolon" => 186,
        "Equal" | "NumpadEqual" => 187,
        "Comma" => 188,
        "Minus" => 189,
        "Period" => 190,
        "Slash" => 191,
        "Backquote" => 192,
        "BracketLeft" => 219,
        "Backslash" => 220,
        "BracketRight" => 221,
        "Quote" => 222,
        _ if code.starts_with("Key") || code.starts_with("Digit") => last,
        _ if code.starts_with("Numpad") => 48 + last,
        _ => code
            .strip_prefix('F')
            .and_then(|number| number.parse::<u16>().ok())
            .map_or(0, |number| 111 + number),
    }
}

fn editing_command(key: &str, modifiers: u8) -> Option<&'static str> {
    if modifiers & META == 0 {
        return None;
    }
    let shift = modifiers & SHIFT != 0;
    match (key.to_ascii_lowercase().as_str(), shift) {
        ("a", false) => Some("selectAll"),
        ("c", false) => Some("copy"),
        ("x", false) => Some("cut"),
        ("z", false) => Some("undo"),
        ("z", true) => Some("redo"),
        _ => None,
    }
}
