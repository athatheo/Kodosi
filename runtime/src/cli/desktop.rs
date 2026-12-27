//! `kodosi desktop`: working with windows from the command line.

use std::{
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use clap::{Subcommand, ValueEnum};
use desktop::{Action as Change, Batch, Direction, Failure, MAX_TEXT, Operation, Point};
use serde_json::{Value, json};

use super::{
    canvas, devices,
    link::Cli,
    print_json, print_text,
    render::{rows, text},
};
use crate::{
    Error, Result,
    check::Checked as _,
    desktop::{DesktopCode as Code, DesktopReply, DesktopTool},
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
    /// Wait up to 45 seconds for the user to resume and return fresh controls. Input is not retried.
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
    /// Use refs from one view. A set step requires value. Both click and press require expect.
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
        } => act(control, Change::Type { text: typed()? }, expect),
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

/// The text on the standard input. One that is too long stays too long, so that the host refuses it.
fn typed() -> Result<String> {
    let mut bytes = Vec::new();
    let mut input = io::stdin().lock().take(MAX_TEXT as u64 + 1);
    input.read_to_end(&mut bytes)?;
    if bytes.len() > MAX_TEXT {
        return Ok("x".repeat(MAX_TEXT + 1));
    }
    String::from_utf8(bytes).map_err(|_| Error::Invalid("Text must be valid UTF-8.".into()))
}

pub(super) fn outside(json: bool) -> Result<u8> {
    output(
        &json!({"code":"refused","message":"Run this in the Kodosi session that will use the window."}),
        json,
    )
}

pub(super) async fn run(action: Action, cli: &mut Cli) -> Result<u8> {
    let Ok(here) = canvas::here(&cli.context) else {
        return outside(cli.json);
    };
    let target = json!({
        "type": "canvas.desktop",
        "sessionId": here["id"],
        "expectedRuntimeIncarnationId": here["incarnationId"],
    });
    let out = match &action {
        Action::Inspect { out, .. } => out.clone(),
        _ => None,
    };
    let mut result = if matches!(action, Action::Batch { .. }) {
        batch(cli, &target).await
    } else {
        let mut call = tool(action)?;
        if let DesktopTool::Focus { computer, .. } | DesktopTool::Windows { computer, .. } =
            &mut call
            && let Some(name) = computer.as_deref()
            && name != "here"
        {
            *computer = Some(devices::id(cli, name, "computer").await?);
        }
        send(cli, &target, call).await?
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
    output(&result, cli.json)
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

async fn send(cli: &mut Cli, target: &Value, call: DesktopTool) -> Result<Value> {
    if !call.is_valid() {
        return Ok(
            json!({"code":"refused","message":"Use current references and at most 4096 bytes of text."}),
        );
    }
    let mut command = target.clone();
    command["tool"] = json!(call);
    let mut answer = cli.request(command).await?;
    Ok(answer["answer"]["result"].take())
}

async fn batch(cli: &mut Cli, target: &Value) -> Value {
    let Ok(mut step) = Batch::read(io::stdin().lock()) else {
        return json!({"code":"refused","message":"Use 1–8 set, click or press steps with refs from one view (16 KiB maximum). See `kodosi skill desktop`."});
    };
    let mut steps = Vec::new();
    let mut result = loop {
        let (action, remaining) = step;
        let reply = send(cli, target, DesktopTool::Use { action })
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

const fn advice(code: Option<Code>) -> &'static str {
    match code {
        Some(Code::AmbiguousWindow) => {
            "More than one window matches. Run desktop windows --find NAME, then desktop use @REF."
        }
        Some(Code::WindowNotFound | Code::TargetGone) => {
            "No matching window. Check desktop windows, then use the current title or @ref."
        }
        Some(Code::NoWindow) => "Run desktop use APP to start.",
        Some(Code::SharingOff) => "The selected computer isn't sharing its desktop.",
        Some(Code::PermissionRequired) => {
            "Check Kodosi’s window-control permissions on the selected computer."
        }
        Some(Code::RecordingRequired | Code::AccessibilityRequired) => {
            "Check the host's Screen Recording and Accessibility settings."
        }
        Some(Code::Busy) => "Another action or session is using this computer.",
        Some(Code::UserBusy) => "No input sent. Let the user finish, then inspect again.",
        Some(Code::Paused) => {
            "Input paused. Run desktop wait-resume once, then use the new controls."
        }
        Some(Code::Stopped) => "The user ended control. Do not reopen the window.",
        Some(Code::Locked) => "The computer is locked. Wait for the owner to unlock it.",
        Some(Code::Asleep) => "The selected computer is asleep. Wake it before trying again.",
        Some(Code::AnotherAccount) => {
            "Another account is active. Wait for the owner to switch back."
        }
        Some(Code::WindowIdentityUnavailable) => {
            "Kodosi could not identify windows in this desktop session."
        }
        Some(Code::StaleView) => "Inspect again. This reference or image is out of date.",
        Some(Code::Offline) => "The selected computer is unavailable. No other computer was used.",
        Some(Code::Unsupported) => "Open Kodosi on the host and check native window access.",
        Some(Code::OutcomeUnknown) => {
            "An event may have landed. Inspect before deciding what to do."
        }
        _ => "Desktop controls are only available to the running program in a private session.",
    }
}

fn output(result: &Value, json: bool) -> Result<u8> {
    let failed =
        !result.is_object() || result["code"].is_string() || result["effect"] == "not_observed";
    if json {
        print_json(result)?;
    } else {
        for line in shown(result) {
            print_text(&line)?;
        }
    }
    Ok(u8::from(failed))
}

fn shown(result: &Value) -> Vec<String> {
    let steps = rows(result, "steps").enumerate().map(|(at, step)| {
        let (effect, delivery) = (&step["effect"], &step["delivery"]);
        format!("Step {}: {effect} ({delivery})", at + 1)
    });
    let mut lines: Vec<_> = steps.collect();
    if result["code"].is_string() {
        let code = serde_json::from_value(result["code"].clone()).ok();
        let reason = result["message"].as_str();
        lines.push(reason.unwrap_or_else(|| advice(code)).to_owned());
        return lines;
    }
    if result["computers"].is_array() {
        let current = result["computer"]["name"].as_str().unwrap_or("here");
        lines.push(format!("Current: {current}"));
    }
    let computers = rows(result, "computers");
    lines.extend(computers.map(|own| format!("{}  {}", text(own, "device"), text(own, "name"))));
    lines.extend(rows(result, "windows").map(|window| {
        let (app, title) = (text(window, "app"), text(window, "title"));
        format!("{}  {app}  {title}", text(window, "ref"))
    }));
    for key in ["state", "delivery", "effect", "view"] {
        lines.extend(result[key].as_str().map(|value| format!("{key}: {value}")));
    }
    lines.extend(rows(result, "controls").map(control));
    if result["controls"].is_array() && result["partial"] == true {
        lines.push("Partial view. Narrow the search with --find.".to_owned());
    }
    lines
}

fn control(row: &Value) -> String {
    let either = |key: &str, yes: &str, no: &str| {
        let word = row[key].as_bool().map(|is| if is { yes } else { no });
        word.map(str::to_owned)
    };
    let notes = [
        (row["read_only"] == true).then(|| "read only".to_owned()),
        either("enabled", "enabled", "disabled"),
        either("selected", "selected", "not selected"),
        row["parent"]
            .as_str()
            .map(|parent| format!("parent {parent}")),
    ];
    let notes: Vec<_> = notes.into_iter().flatten().collect();
    let value = row.get("value").map_or_else(String::new, Value::to_string);
    let (role, label) = (&row["role"], &row["label"]);
    let line = format!("{}  {role}  {label}  {value}", text(row, "ref"));
    if notes.is_empty() {
        line
    } else {
        format!("{line} ({})", notes.join(", "))
    }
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
