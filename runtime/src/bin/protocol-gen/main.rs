//! Writes the contract file between the engine and the apps from the types of the engine.

use std::{
    fs,
    path::{Path, PathBuf},
};

use kodosi_runtime::{Result, chat, pipe, protocol};
use serde_json::{Map, Value, json};

mod brief;
mod shapes;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

use brief::{fields_of, shown, write};
use shapes::{Direction, Names, schema};

/// The fields that every message of a kind has around its own.
fn envelope(around: &Value, body: &Value, names: &Names) -> Value {
    let (mut around, body) = (around["oneOf"][0].clone(), &body["oneOf"][0]);
    if let Some(fields) = around["properties"].as_object_mut() {
        fields.retain(|name, _| body["properties"].get(name).is_none());
    }
    fields_of(&around, None, names)
}

fn rendered() -> Result<String> {
    let names = Names::default();
    let part = |shape: Result<Value>| {
        shape.inspect(|shape| drop(names.borrow_mut().remove(&shape.to_string())))
    };
    let event = part(schema::<protocol::Event>(Direction::Output, &names))?;
    let events = part(schema::<protocol::EventBody>(Direction::Output, &names))?;
    let frames = part(schema::<chat::ChatFrame>(Direction::Output, &names))?;
    let command = part(schema::<protocol::CommandEnvelope>(
        Direction::Input,
        &names,
    ))?;
    let commands = part(schema::<protocol::Command>(Direction::Input, &names))?;
    let requests = part(schema::<chat::ChatRequest>(Direction::Input, &names))?;
    let named = names.borrow().values().cloned().collect::<Vec<_>>();
    let mut types = named
        .iter()
        .filter_map(|(name, shape)| Some((name.clone()?, shown(shape, &names))))
        .collect::<Map<_, _>>();
    // The parts of a flattened type stand where it is used, so nothing names it.
    types.remove("Reply");
    let value = json!({
        "protocolVersion":protocol::VERSION,
        "types":types,
        "everyCommand":envelope(&command, &commands, &names),
        "commands":shown(&commands, &names),
        "everyEvent":envelope(&event, &events, &names),
        "events":shown(&events, &names),
        "chat":{"pipe":pipe::CHAT_PIPE,"frames":shown(&frames, &names),"requests":shown(&requests, &names)},
        "video":video(),
    });
    let mut out = String::new();
    write(&value, 0, &mut out);
    Ok(out + "\n")
}

fn video() -> Value {
    json!({
        "detail":"on_video_detail receives a borrowed binary Selkies still update (8). A reset or clear applies to the immediately following video frame. A partially superseded tile has local kind 3. The tile rectangle is followed by a big-endian u16 count and that many tile-relative (x,y,width,height) u16 rectangles. These rectangles restrict the following PNG to unchanged pixels. The runtime returns tile receipts separately. The app acknowledges video only.",
        "calls":"After kodosi_video_watch, the runtime calls on_video_message, on_video_detail, on_video_sound and on_video_frame in pipe order. Callbacks run one at a time on the pipe’s thread. Only frames the decoder can accept reach on_video_frame. The app waits up to about one second for a slow decoder. It returns failed only if the decoder cannot continue.",
        "acknowledgements":"The runtime acknowledges frames in arrival order. It acknowledges a frame the decoder cannot accept on receipt. For a frame sent to the app, it waits for on_video_frame to return. It requests a keyframe after failed or kodosi_video_restart. While waiting, it repeats the request once per second if frames keep coming.",
        "stale":"The runtime calls on_video_stale with true when a slow repair or a silent stream makes the picture stale. The app pauses the picture. If the stream confirms the picture is current without sending a frame, the runtime calls on_video_stale with false. The next on_video_frame also ends the pause.",
        "connection":"A desktop app watches each pipe on a separate local connection. The hello names the pipe. The host sends 0 and JSON, 1 and a frame, 3 and browser audio, 8 and an original-color tile, or 2 with the on_video_stale flag (1 or 0). The app answers each video frame with 3 (taken) or 4 (failed). It sends 5 when its decoder restarts.",
    })
}

fn contract_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../protocol/desktop-runtime.json")
}

fn main() -> Result<()> {
    fs::write(contract_file(), rendered()?)?;
    Ok(())
}
