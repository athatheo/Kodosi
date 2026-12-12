use serde::Serialize;
use serde_json::{Value, json};

use stream::viewer::{Input, KeyAction, MouseAction, MouseButton, Pressed};

use crate::devtools::{Answer, Devtools, Slot};

/// Chromium's mouse and keyboard state belongs to one DevTools session.
/// Keep space for the matching releases before delivering a press, even when
/// pointer traffic or a large paste fills the shared command queue.
#[derive(Default)]
pub(crate) struct Device {
    session: Option<String>,
    pressed: Pressed,
    releases: Vec<Slot>,
}

const MOUSE: &str = "Input.dispatchMouseEvent";
const KEY: &str = "Input.dispatchKeyEvent";
const CANCEL_MOUSE: usize = 3;

impl Device {
    pub(crate) fn idle(&self) -> bool {
        self.pressed.idle()
    }

    pub(crate) fn dragging(&self) -> bool {
        self.pressed.dragging()
    }

    pub(crate) fn send(
        &mut self,
        tools: &Devtools,
        session: String,
        event: Input,
    ) -> Option<Answer> {
        if self.session.as_ref().is_some_and(|old| old != &session) {
            self.interrupt(tools);
        }
        let room = self.admit(tools, &event)?;
        let answer = dispatch(tools, room, &session, event);
        self.session = (!self.idle()).then_some(session);
        answer
    }

    fn admit(&mut self, tools: &Devtools, event: &Input) -> Option<Slot> {
        let reserve = match event {
            Input::Key {
                action: KeyAction::Up,
                ..
            }
            | Input::Mouse {
                action: MouseAction::Release,
                ..
            } => {
                if !self.pressed.accept(event) {
                    return None;
                }
                let room = self.releases.pop();
                self.trim();
                return room;
            }
            Input::Key {
                action: KeyAction::Down,
                ..
            } => 1,
            Input::Mouse {
                action: MouseAction::Press,
                ..
            } => CANCEL_MOUSE,
            _ => 0,
        };
        let room = tools.reserve()?;
        for _ in 0..reserve {
            let Some(slot) = tools.reserve() else {
                self.trim();
                return None;
            };
            self.releases.push(slot);
        }
        let accepted = self.pressed.accept(event);
        // Repeats need just one key-up. Rejected presses need none.
        if reserve != 0 {
            self.trim();
        }
        accepted.then_some(room)
    }

    fn trim(&mut self) {
        self.releases
            .truncate(self.pressed.held_keys() + usize::from(self.dragging()) * CANCEL_MOUSE);
    }

    pub(crate) fn interrupt(&mut self, tools: &Devtools) -> Option<Answer> {
        let session = self.session.take()?;
        let mut answer = None;
        for mut event in std::mem::take(&mut self.pressed).released() {
            if let Input::Mouse { x, y, clicks, .. } = &mut event {
                // A normal up at the last point activates the pressed link. Stop
                // native drag-and-drop and clear pointer capture outside the page
                // before sending the matching up. A zero clickCount alone still clicks.
                tools.send_reserved(
                    self.releases.pop()?,
                    "Input.cancelDragging",
                    &json!({}),
                    &session,
                );
                *x = -1.;
                *y = -1.;
                *clicks = 0;
                let reset =
                    json!({"type":"mouseMoved", "x": *x, "y": *y, "button":"none", "buttons":0});
                tools.send_reserved(self.releases.pop()?, MOUSE, &reset, &session);
            }
            if let Some(sent) = dispatch(tools, self.releases.pop()?, &session, event) {
                answer = Some(sent);
            }
        }
        debug_assert!(self.releases.is_empty());
        answer
    }
}

// Serialize pointer parameters directly into the command on the motion path.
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

fn dispatch(tools: &Devtools, slot: Slot, session: &str, event: Input) -> Option<Answer> {
    let mac = cfg!(target_os = "macos");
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
            let params = Mouse {
                kind,
                x,
                y,
                button,
                buttons: if action == MouseAction::Release {
                    0
                } else {
                    held
                },
                click_count: clicks,
                delta_x,
                delta_y,
                modifiers: host_modifiers(modifiers, mac),
            };
            if action != MouseAction::Move {
                return Some(tools.request(slot, MOUSE, &params, Some(session)));
            }
            tools.send_reserved(slot, MOUSE, &params, session);
        }
        Input::Key {
            action,
            key,
            code,
            text,
            key_code,
            modifiers,
        } => {
            let params = key_event(
                action,
                &key,
                &code,
                text.as_deref(),
                key_code,
                modifiers,
                mac,
            );
            tools.send_reserved(slot, KEY, &params, session);
        }
        Input::Text { text } => {
            tools.send_reserved(slot, "Input.insertText", &json!({ "text": text }), session)
        }
    }
    None
}

const META: u8 = 4;
const CONTROL: u8 = 2;
const SHIFT: u8 = 8;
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
    key_code: u32,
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
        "windowsVirtualKeyCode": key_code,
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
