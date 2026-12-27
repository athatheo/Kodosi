//! The commands for the canvas of a session: what it shows, its shared browser and its documents.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    arguments::Action,
    link::{Cli, Context, path},
    print_text,
    render::{rows, text},
};
use crate::{
    Error, Result,
    pipe::{BROWSER_PIPE, SCREEN_PIPE},
};

const NO_SESSION: &str =
    "This shell is not in a running Kodosi session on this computer, so it has no canvas.";
const WINDOW: &str = "window";

#[derive(Subcommand)]
pub(super) enum CanvasAction {
    /// List items shown on this session's canvas.
    List,
    /// Remove items from this session's canvas by name, or pass --all.
    Remove {
        /// File name or path of each item to remove, or "browser" or "screen".
        names: Vec<String>,
        /// Remove all files from the canvas.
        #[arg(long, conflicts_with = "names")]
        all: bool,
    },
}

/// What has the canvas that this command works on: the session that it runs in, or Dosi on this
/// computer. Both have an `id`, an `incarnationId` and a `canvas`.
pub(super) fn here(context: &Context) -> Result<&Value> {
    super::this_session()
        .and_then(|id| context.session(Uuid::parse_str(&id).ok()?).ok())
        .or_else(|| dosi_canvas(context))
        .ok_or_else(|| Error::Invalid(NO_SESSION.to_owned()))
}

fn dosi_canvas(context: &Context) -> Option<&Value> {
    std::env::var_os(crate::dosi::TOKEN_VARIABLE)?;
    let mut canvases = rows(context.latest("dosi.canvases"), "canvases");
    canvases.find(|canvas| canvas["kind"] == "local")
}

pub(super) async fn without_session(action: &Action, data_root: &Path) -> Result<Option<u8>> {
    match action {
        Action::Doc { arguments } => {
            if let Err(usage) = crate::canvas::DocumentAction::parse(arguments.clone()) {
                usage.print()?;
                return Ok(Some(u8::try_from(usage.exit_code()).unwrap_or(2)));
            }
        }
        Action::Browser { arguments } => {
            if let Some((text, code)) = crate::canvas::BrowserCommand::parse(arguments)
                .answer_alone(data_root)
                .await
                .map_err(|problem| Error::Other(problem.to_string()))?
            {
                print_text(&text)?;
                return Ok(Some(u8::try_from(code).unwrap_or(1)));
            }
        }
        Action::Ide(_) | Action::Show { .. } | Action::Canvas { .. } => {}
        _ => return Ok(None),
    }
    if super::this_session().is_none() && std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_none() {
        return Err(Error::Invalid(NO_SESSION.to_owned()));
    }
    Ok(None)
}

/// Runs a command on the canvas of this session, from this folder, and gives its exit code.
pub(super) async fn use_here(mut command: Value, cli: &mut Cli) -> Result<u8> {
    command["sessionId"] = here(&cli.context)?["id"].clone();
    command["folder"] = json!(path(Path::new("."))?);
    let event = cli.request(command).await?;
    let answer = &event["answer"];
    cli.show(&event, &text(answer, "text"))?;
    let code = answer["code"].as_i64();
    Ok(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

pub(super) fn show(things: &[PathBuf]) -> Result<Value> {
    let mut paths = Vec::new();
    let mut address = None;
    let mut browser = false;
    let mut screen = None;
    let mut things = things.iter();
    while let Some(thing) = things.next() {
        match thing.to_str() {
            Some(BROWSER_PIPE) => browser = true,
            Some(SCREEN_PIPE) => screen = Some(json!({"kind":"screen"})),
            Some(WINDOW) => {
                let words = things.by_ref().map(|word| word.to_string_lossy());
                let words = words.collect::<Vec<_>>().join(" ");
                if words.is_empty() {
                    return Err(Error::Invalid(
                        "Name the window by words of its app or title.".to_owned(),
                    ));
                }
                screen = Some(json!({"kind":"window","words":words}));
            }
            Some(word) if crate::canvas::is_address(word) => {
                if address.replace(word).is_some() {
                    return Err(Error::Invalid("Show one address at a time.".to_owned()));
                }
            }
            _ => paths.push(path(thing)?),
        }
    }
    Ok(
        json!({"type":"canvas.show","paths":paths,"address":address,"browser":browser,"screen":screen}),
    )
}

pub(super) async fn run(action: Option<CanvasAction>, cli: &mut Cli) -> Result<()> {
    let here = here(&cli.context)?;
    let canvas = &here["canvas"];
    let Some(CanvasAction::Remove { names, all }) = action else {
        return cli.show(canvas, &listed(canvas));
    };
    if names.is_empty() && !all {
        return Err(Error::Invalid(
            "Name the items to take off, or use --all.".to_owned(),
        ));
    }
    let keys = names.iter().map(|name| key(canvas, name));
    let keys = keys.collect::<Result<Vec<_>>>()?;
    let request = json!({"type":"remove","keys":keys});
    let command = json!({"type":"canvas.request","sessionId":here["id"],"request":request});
    let words = |_: &Value, _: &Context| {
        let gone = if names.is_empty() {
            "its files".to_owned()
        } else {
            names.join(", ")
        };
        format!("The canvas no longer shows {gone}.")
    };
    cli.run(command, words).await
}

fn key(canvas: &Value, name: &str) -> Result<String> {
    if [BROWSER_PIPE, SCREEN_PIPE].contains(&name) {
        return Ok(name.to_owned());
    }
    let named = rows(canvas, "items").filter(|item| item["name"] == name || item["key"] == name);
    let matching: Vec<_> = named.filter_map(|item| item["key"].as_str()).collect();
    match matching[..] {
        [key] => Ok(key.to_owned()),
        [] => Err(Error::Invalid(format!(
            "The canvas shows no {name}. Run kodosi canvas to list what it shows."
        ))),
        _ => Err(Error::Invalid(format!(
            "The canvas shows more than one {name}. Name it by its path."
        ))),
    }
}

fn listed(canvas: &Value) -> String {
    let items = rows(canvas, "items").map(|item| {
        let missing = if item["missing"] == true {
            " (missing)"
        } else {
            ""
        };
        let (name, kind, key) = (text(item, "name"), text(item, "kind"), text(item, "key"));
        format!("{name}  {kind}{missing}\n  {key}")
    });
    let mut lines: Vec<_> = items.collect();
    let browser = &canvas["browser"];
    if browser.is_object() {
        let mut line = format!("browser  {}", text(browser, "state"));
        let tab = rows(browser, "tabs").find(|tab| tab["active"] == true);
        if let Some(address) = tab.and_then(|tab| tab["url"].as_str()) {
            line = format!("{line}  {address}");
        }
        lines.push(line);
    }
    let screen = &canvas["screen"];
    if screen.is_object() {
        lines.push(if screen["shared"] == true {
            "screen  this computer's screen, for its owner's devices".to_owned()
        } else {
            "screen  this computer's screen, which its owner's devices see once the person at it turns sharing on in Kodosi's settings".to_owned()
        });
    }
    if lines.is_empty() {
        "The canvas of this session shows nothing.".to_owned()
    } else {
        lines.join("\n")
    }
}
