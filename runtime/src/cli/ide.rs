//! Reveal a specific place in the IDE only on the user's request. These are display commands.

use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use serde_json::json;

use super::{canvas, link::Cli};
use crate::{Error, Result, canvas::CodeTarget};

#[derive(Subcommand)]
pub(super) enum Action {
    /// Show the IDE on the canvas, keeping the viewer's place.
    Open,
    /// Show a source file, optionally pointing to lines or exact text.
    File {
        path: PathBuf,
        /// Highlight exact text on one line. Use --lines to narrow the search.
        #[arg(long)]
        text: Option<String>,
        #[command(flatten)]
        location: Location,
    },
    /// Review working changes, or the changes staged for commit.
    Diff {
        path: Option<PathBuf>,
        #[arg(long)]
        staged: bool,
        #[command(flatten)]
        location: Location,
        #[arg(long, value_enum)]
        side: Option<Side>,
    },
    /// Review a commit, optionally pointing to a path in that revision.
    Commit {
        revision: String,
        #[arg(long)]
        path: Option<PathBuf>,
        #[command(flatten)]
        location: Location,
        #[arg(long, value_enum)]
        side: Option<Side>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Side {
    Old,
    New,
}

#[derive(Args, Default)]
pub(super) struct Location {
    /// One-based line number or range such as 16-18.
    #[arg(long, value_parser = lines)]
    lines: Option<(u32, u32)>,
}

fn lines(value: &str) -> std::result::Result<(u32, u32), &'static str> {
    let (a, b) = value.split_once('-').unwrap_or((value, value));
    match (a.parse(), b.parse()) {
        (Ok(a), Ok(b)) if a > 0 && a <= b => Ok((a, b)),
        _ => Err("Use a line number or an inclusive range such as 16-18."),
    }
}

fn relative(root: &Path, path: PathBuf) -> Result<String> {
    let absolute = std::path::absolute(path)?;
    let relative = absolute
        .strip_prefix(root)
        .map_err(|_| Error::Invalid("Choose a path in this checkout.".to_owned()))?;
    relative
        .to_str()
        .map(|name| name.replace(std::path::MAIN_SEPARATOR, "/"))
        .ok_or_else(|| Error::Invalid("The file name is not UTF-8.".to_owned()))
}

async fn commit_id(root: &Path, revision: &str) -> Result<String> {
    let name = format!("{revision}^{{commit}}");
    let args = ["rev-parse", "--verify", "--end-of-options", &name];
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        crate::git::run(root, &args),
    )
    .await
    .map_err(|_| Error::Busy)?
    .map_err(|error| match error {
        Error::Invalid(_) => Error::Invalid(format!(
            "Cannot resolve {revision:?}. Use a local commit ID, branch or tag."
        )),
        other => other,
    })
}

pub(super) async fn run(action: Action, cli: &mut Cli) -> Result<u8> {
    let root = crate::code::root(&std::env::current_dir()?)?;
    let mut target = CodeTarget {
        at: 0,
        root: root.to_string_lossy().into_owned(),
        kind: "open".into(),
        path: None,
        from: None,
        to: None,
        start_column: None,
        end_column: None,
        staged: false,
        commit: None,
        side: None,
        agent: None,
        version: None,
    };
    let mut phrase = None;
    let (path, location, side) = match action {
        Action::Open => (None, Location::default(), None),
        Action::File {
            path,
            location,
            text,
        } => {
            target.kind = "file".into();
            phrase = text;
            (Some(path), location, None)
        }
        Action::Diff {
            path,
            staged,
            location,
            side,
        } => {
            target.kind = "diff".into();
            target.staged = staged;
            (path, location, side)
        }
        Action::Commit {
            revision,
            path,
            location,
            side,
        } => {
            target.kind = "commit".into();
            target.commit = Some(commit_id(&root, &revision).await?);
            (path, location, side)
        }
    };
    if path.is_none() && location.lines.is_some() {
        let message = if target.commit.is_some() {
            "Include --path when pointing to lines in a commit."
        } else {
            "Include a file path when pointing to lines in a diff."
        };
        return Err(Error::Invalid(message.to_owned()));
    }
    target.path = path.map(|p| relative(&root, p)).transpose()?;
    (target.from, target.to) = location.lines.unzip();
    target.side = side.map(|s| match s {
        Side::Old => "old".into(),
        Side::New => "new".into(),
    });
    if !target.valid() {
        return Err(Error::Invalid(
            "Choose a path in this checkout and valid line numbers.".to_owned(),
        ));
    }
    crate::code::prepare_reveal(&mut target, phrase.as_deref()).await?;
    canvas::use_here(json!({"type":"canvas.show","code":target}), cli).await
}
