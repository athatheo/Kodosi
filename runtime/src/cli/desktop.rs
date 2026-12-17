use std::{
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use clap::{Subcommand, ValueEnum};
use desktop::{Action as Change, Batch, Direction, Failure, MAX_TEXT, Operation, Point};
use serde_json::{Value, json};

use super::{Context, canvas, print_json, print_text, request};
use crate::{
    Error, Result,
    desktop::{DesktopReply, DesktopTool},
    local_host,
};

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Way {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Subcommand)]
pub(super) enum Action {
    /// List the current computer and online destinations for --computer.
    Spaces,
    /// Find native windows by app or title. Use a returned @ref to disambiguate.
    Windows {
        /// Computer name, device ID, or "here" for the session host.
        #[arg(long)]
        computer: Option<String>,
        #[arg(long)]
        find: Option<String>,
    },
    /// Use an app, title or @ref and read its controls. Switches windows without raising them.
    Use {
        window: String,
        /// Computer name, device ID, or "here" for the session host.
        #[arg(long)]
        computer: Option<String>,
        #[arg(long)]
        find: Option<String>,
    },
    /// Recover the current run without reading the app.
    Status,
    /// Wait up to 45 seconds for the user to resume and return fresh controls. Never retries input.
    WaitResume,
    /// Read current controls. Only --image asks for a window screenshot.
    Inspect {
        #[arg(long, conflicts_with = "image")]
        find: Option<String>,
        /// Include a PNG of the current window. Requires --json.
        #[arg(long)]
        image: bool,
        /// Write the PNG to a new file here and return its path instead of base64.
        #[arg(long, requires = "image", value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Highlight a current control without clicking.
    Point {
        control: String,
        /// Short guidance shown by the pointer. Do not include sensitive data.
        #[arg(long)]
        note: Option<String>,
    },
    /// Click a control, or recheck the window image and click at --at X,Y using --view.
    Click {
        #[arg(required_unless_present = "view", conflicts_with = "view")]
        control: Option<String>,
        #[arg(long, requires = "at")]
        view: Option<String>,
        #[arg(long, requires = "view", value_parser = point)]
        at: Option<Point>,
        #[arg(long, requires = "control")]
        expect: Option<String>,
        /// Check the value of another control from this view, such as a counter.
        #[arg(long, requires = "expect")]
        expect_ref: Option<String>,
    },
    /// Set and verify a value, including checked or unchecked.
    Set {
        control: String,
        value: String,
        #[arg(long)]
        expect: Option<String>,
    },
    /// Read text from stdin without putting it in the command line.
    Type {
        control: String,
        #[arg(long, required = true)]
        stdin: bool,
        #[arg(long)]
        expect: Option<String>,
    },
    /// Send a key to a current control.
    Press {
        control: String,
        key: String,
        #[arg(long)]
        expect: Option<String>,
    },
    /// Scroll at a current control.
    Scroll {
        control: String,
        direction: Way,
        #[arg(default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=100))]
        amount: u32,
    },
    /// Recheck the window image and drag between X,Y positions in it.
    Drag {
        #[arg(long)]
        view: String,
        #[arg(long, value_parser = point)]
        from: Point,
        #[arg(long, value_parser = point)]
        to: Point,
    },
    /// Wait for a control to have a value, not just for a repaint.
    Wait {
        control: String,
        #[arg(long)]
        expect: String,
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=30))]
        timeout: u32,
    },
    /// Read 1–8 already-decided steps from stdin as a JSON array (16 KiB maximum).
    /// Use refs from one view. Set requires value; click and press require expect.
    /// Each step must verify before the next. Run `kodosi skill desktop` for examples.
    Batch {
        #[arg(long, required = true)]
        stdin: bool,
    },
    /// End this session's access without closing the window.
    Release,
}

fn point(value: &str) -> std::result::Result<Point, &'static str> {
    let (x, y) = value.split_once(',').ok_or("Use X,Y in image pixels.")?;
    Ok(Point {
        x: x.parse().map_err(|_| "Invalid X coordinate.")?,
        y: y.parse().map_err(|_| "Invalid Y coordinate.")?,
    })
}

fn tool(action: Action) -> Result<DesktopTool> {
    let act = |control, change, expect| Operation::Act {
        control,
        change,
        expect,
    };
    let action = match action {
        Action::Spaces => return Ok(DesktopTool::Spaces {}),
        Action::Windows { computer, find } => return Ok(DesktopTool::Windows { computer, find }),
        Action::Use {
            window,
            computer,
            find,
        } => {
            return Ok(DesktopTool::Focus {
                window,
                computer,
                find,
            });
        }
        Action::Status => return Ok(DesktopTool::Status {}),
        Action::WaitResume => return Ok(DesktopTool::WaitResume {}),
        Action::Inspect { find, image, .. } => Operation::Inspect { find, image },
        Action::Point { control, note } => act(control, Change::Point { note }, None),
        Action::Click {
            control: Some(control),
            expect,
            expect_ref,
            ..
        } => act(control, Change::Click { expect_ref }, expect),
        Action::Click {
            view: Some(view),
            at: Some(at),
            ..
        } => Operation::ClickAt { view, at },
        Action::Click { .. } => {
            return Err(Error::Invalid("Use a control or --view and --at.".into()));
        }
        Action::Set {
            control,
            value,
            expect,
        } => act(control, Change::Set { value }, expect),
        Action::Type {
            control,
            stdin: _,
            expect,
        } => {
            let mut bytes = Vec::new();
            io::stdin()
                .lock()
                .take(MAX_TEXT as u64 + 1)
                .read_to_end(&mut bytes)?;
            let text = if bytes.len() > MAX_TEXT {
                "x".repeat(MAX_TEXT + 1)
            } else {
                String::from_utf8(bytes)
                    .map_err(|_| Error::Invalid("Text must be valid UTF-8.".into()))?
            };
            act(control, Change::Type { text }, expect)
        }
        Action::Press {
            control,
            key,
            expect,
        } => act(control, Change::Press { key }, expect),
        Action::Scroll {
            control,
            direction,
            amount,
        } => {
            let direction = match direction {
                Way::Up => Direction::Up,
                Way::Down => Direction::Down,
                Way::Left => Direction::Left,
                Way::Right => Direction::Right,
            };
            act(control, Change::Scroll { direction, amount }, None)
        }
        Action::Drag { view, from, to } => Operation::Drag { view, from, to },
        Action::Wait {
            control,
            expect,
            timeout,
        } => Operation::Wait {
            control,
            expect,
            seconds: timeout,
        },
        Action::Batch { .. } => unreachable!("a batch is not a host tool"),
        Action::Release => return Ok(DesktopTool::Release {}),
    };
    Ok(DesktopTool::Use { action })
}

pub(super) fn outside(json_output: bool) -> Result<u8> {
    output(
        &json!({"code":"refused","message":"Run this in the Kodosi session that will use the window."}),
        json_output,
    )
}

pub(super) async fn execute(
    action: Action,
    client: &mut local_host::Client,
    context: &mut Context,
    json_output: bool,
) -> Result<u8> {
    let Ok((id, _)) = canvas::canvas_here(context) else {
        return outside(json_output);
    };
    let entry = context.session(id).ok().or_else(|| {
        context.latest.get("dosi.canvases")?["canvases"]
            .as_array()?
            .iter()
            .find(|c| c["id"] == id.to_string())
    });
    let Some(incarnation) = entry.and_then(|e| e["incarnationId"].as_str()) else {
        return outside(json_output);
    };
    let target =
        json!({"type":"canvas.desktop","sessionId":id,"expectedRuntimeIncarnationId":incarnation});
    let out = match &action {
        Action::Inspect { out, .. } => out.clone(),
        _ => None,
    };
    let mut result = if matches!(action, Action::Batch { .. }) {
        batch(client, context, &target, json_output).await
    } else {
        let mut call = tool(action)?;
        if let DesktopTool::Focus { computer, .. } | DesktopTool::Windows { computer, .. } =
            &mut call
            && let Some(name) = computer.as_deref()
            && name != "here"
        {
            *computer = Some(super::device_id(client, context, name, "computer").await?);
        }
        send(client, context, &target, call, json_output).await?
    };
    if let Some(fields) = result.as_object_mut() {
        fields.remove("kind");
        if fields.contains_key("computers") && fields.get("computer").is_some_and(Value::is_null) {
            fields.insert(
                "computer".into(),
                json!({"device":"here","name":"This computer"}),
            );
        }
        if let Some(Value::Object(rows)) = fields.remove("observation") {
            fields.extend(rows);
        }
        fields.retain(|_, value| !value.is_null());
    }
    if let Some(path) = out
        && result.get("code").is_none()
    {
        save_image(&mut result["image"], &path)?;
    }
    output(&result, json_output)
}

fn save_image(image: &mut Value, path: &Path) -> Result<()> {
    let missing = || Error::Other("The window did not return a PNG.".into());
    let data = image
        .as_object_mut()
        .and_then(|fields| fields.remove("data"))
        .ok_or_else(missing)?;
    let png = STANDARD
        .decode(data.as_str().ok_or_else(missing)?)
        .map_err(|_| missing())?;
    if image["mime"] != "image/png" || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(missing());
    }
    let path = std::path::absolute(path)?;
    let file = path
        .to_str()
        .ok_or_else(|| Error::Invalid("The output path must be text.".into()))?;
    let parent = path
        .parent()
        .ok_or_else(|| Error::Invalid("Name a new file.".into()))?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(&png)?;
    temporary.persist_noclobber(&path).map_err(|e| e.error)?;
    image["path"] = json!(file);
    Ok(())
}

async fn send(
    client: &mut local_host::Client,
    context: &mut Context,
    target: &Value,
    call: DesktopTool,
    json_output: bool,
) -> Result<Value> {
    if !call.valid() {
        return Ok(
            json!({"code":"refused","message":"Use current references and at most 4096 bytes of text."}),
        );
    }
    let mut command = target.clone();
    command["tool"] = json!(call);
    let mut answer = request(client, context, command, json_output).await?;
    Ok(answer["answer"]["result"].take())
}

async fn batch(
    client: &mut local_host::Client,
    context: &mut Context,
    target: &Value,
    json_output: bool,
) -> Value {
    let Ok(mut step) = Batch::read(io::stdin().lock()) else {
        return json!({"code":"refused","message":"Use 1–8 set, click or press steps with refs from one view (16 KiB maximum). See `kodosi skill desktop`."});
    };
    let mut steps = Vec::new();
    let mut result = loop {
        let (action, remaining) = step;
        let reply = send(
            client,
            context,
            target,
            DesktopTool::Use { action },
            json_output,
        )
        .await
        .ok()
        .and_then(|v| serde_json::from_value::<DesktopReply>(v).ok());
        match reply {
            Some(DesktopReply::Applied {
                delivery,
                effect,
                observation: Some(observation),
            }) => {
                steps.push(json!({"delivery":delivery,"effect":effect}));
                match remaining.advance(effect, &observation) {
                    Ok(Some(next)) => step = next,
                    Ok(None) => break json!({"observation": observation}),
                    Err(Failure::StaleView) => {
                        break json!({
                            "code":"stale_view", "observation":observation,
                            "message":"Stopped. A remaining control was missing, ambiguous or unavailable."
                        });
                    }
                    Err(_) => {
                        break json!({
                            "code":"not_observed", "observation":observation,
                            "message":"Stopped. The expected effect was not verified. Inspect before deciding what to do."
                        });
                    }
                }
            }
            Some(DesktopReply::Failed { code, message }) => {
                break json!({"code":code,"message":message});
            }
            _ => break json!({"code":"outcome_unknown"}),
        }
    };
    result["steps"] = json!(steps);
    result
}

fn output(result: &Value, json_output: bool) -> Result<u8> {
    let code = result["code"].as_str();
    let failed = code.is_some() || result["effect"] == "not_observed" || !result.is_object();
    if json_output {
        print_json(result)?;
        return Ok(u8::from(failed));
    }

    if let Some(steps) = result["steps"].as_array() {
        for (i, step) in steps.iter().enumerate() {
            print_text(&format!(
                "Step {}: {} ({})",
                i + 1,
                step["effect"],
                step["delivery"]
            ))?;
        }
    }
    if let Some(code) = code {
        let recovery = match code {
            "ambiguous_window" => {
                "More than one window matches. Run desktop windows --find NAME, then desktop use @REF."
            }
            "window_not_found" | "target_gone" => {
                "No matching window. Check desktop windows, then use the current title or @ref."
            }
            "no_window" => "Run desktop use APP to start.",
            "sharing_off" => "The selected computer isn't sharing its desktop.",
            "recording_required" | "accessibility_required" => {
                "Check the host's Screen Recording and Accessibility settings."
            }
            "busy" => "Another action or session is using this computer.",
            "user_busy" => "No input sent. Let the user finish, then inspect again.",
            "paused" => "Input paused. Run desktop wait-resume once, then use the new controls.",
            "stopped" => "The user ended control. Do not reopen the window.",
            "locked" => "The computer is locked. Wait for the owner to unlock it.",
            "stale_view" => "Inspect again. This reference or image is out of date.",
            "offline" => "The selected computer is unavailable. No other computer was used.",
            "unsupported" => "Open Kodosi on the host and check native window access.",
            "outcome_unknown" => "An event may have landed. Inspect before deciding what to do.",
            _ => "Desktop controls are only available to the running program in a private session.",
        };
        print_text(result["message"].as_str().unwrap_or(recovery))?;
    } else {
        if let Some(computers) = result["computers"].as_array() {
            print_text(&format!(
                "Current: {}",
                result["computer"]["name"].as_str().unwrap_or("here")
            ))?;
            for computer in computers {
                print_text(&format!(
                    "{}  {}",
                    computer["device"].as_str().unwrap_or_default(),
                    computer["name"].as_str().unwrap_or_default()
                ))?;
            }
        }
        if let Some(windows) = result["windows"].as_array() {
            for window in windows {
                print_text(&format!(
                    "{}  {}  {}",
                    window["ref"].as_str().unwrap_or_default(),
                    window["app"].as_str().unwrap_or_default(),
                    window["title"].as_str().unwrap_or_default()
                ))?;
            }
        }
        for key in ["state", "delivery", "effect", "view"] {
            if let Some(value) = result[key].as_str() {
                print_text(&format!("{key}: {value}"))?;
            }
        }
        if let Some(controls) = result["controls"].as_array() {
            for row in controls {
                let mut context = Vec::new();
                if row["read_only"] == true {
                    context.push("read only".to_owned());
                }
                if let Some(enabled) = row["enabled"].as_bool() {
                    context.push(if enabled { "enabled" } else { "disabled" }.to_owned());
                }
                if let Some(selected) = row["selected"].as_bool() {
                    context.push(if selected { "selected" } else { "not selected" }.to_owned());
                }
                if let Some(parent) = row["parent"].as_str() {
                    context.push(format!("parent {parent}"));
                }
                print_text(&format!(
                    "{}  {}  {}  {}{}",
                    row["ref"].as_str().unwrap_or_default(),
                    row["role"],
                    row["label"],
                    row.get("value").map_or_else(String::new, Value::to_string),
                    if context.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", context.join(", "))
                    }
                ))?;
            }
            if result["partial"] == true {
                print_text("Partial view. Narrow the search with --find.")?;
            }
        }
    }
    Ok(u8::from(failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_output_keeps_pixels_out_of_the_transcript_and_never_overwrites_a_file() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("window.png");
        let bytes = b"\x89PNG\r\n\x1a\nfirst";
        let mut image = json!({"mime":"image/png","data":STANDARD.encode(bytes),"width":80});
        save_image(&mut image, &path).unwrap();
        assert_eq!(image["path"], json!(path));
        assert!(image.get("data").is_none());
        let mut other =
            json!({"mime":"image/png","data":STANDARD.encode(b"\x89PNG\r\n\x1a\nother")});
        assert!(save_image(&mut other, &path).is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}
