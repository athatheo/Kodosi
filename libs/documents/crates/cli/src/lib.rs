mod seat;

use std::{
    collections::HashMap,
    io::Read as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use clap::{Args, Subcommand};
use document::Query;
use documents::{Documents, Formats, OpenError, Viewer, publish_new};
use docx::Docx;
use pdf::Pdf;
use plain::Plain;
use pptx::Pptx;
use seat::Seat;
use serde_json::{Value, json};
use tokio::sync::{OwnedMappedMutexGuard, OwnedMutexGuard};
use xlsx::Xlsx;

const SEAT_KEPT: Duration = Duration::from_secs(30);
const FORGET_EVERY: Duration = Duration::from_secs(5);
const MOST_TEXT: u64 = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Failed {
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Says(String),
    #[error("{0}")]
    Refused(String),
}

#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Create a new .docx, .xlsx, or .pptx file.
    New(NewArguments),
    /// Print document contents with IDs or cell references and the current revision.
    Read(ReadArguments),
    /// Apply a batch of named operations atomically.
    Apply(ApplyArguments),
    /// Report formula errors, out-of-bounds shapes, and other document issues.
    Check(FileArguments),
    /// Show connected viewers and their current selections.
    Selection(FileArguments),
    /// Print available operations and their fields for a format.
    Guide(GuideArguments),
}

#[derive(Debug, Clone, Args)]
pub struct NewArguments {
    pub file: PathBuf,
    /// Source Markdown, CSV, or JSON file to populate the new document.
    #[arg(long)]
    pub from: Option<PathBuf>,
}

#[derive(Debug, Clone, Args)]
pub struct ReadArguments {
    pub file: PathBuf,
    /// Target location: block ID, cell range (e.g. Sheet1!A1:C9), slide ID, page number, or text
    /// line range (e.g. 10-20).
    #[arg(long = "where")]
    pub place: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ApplyArguments {
    pub file: PathBuf,
    /// Operations as inline JSON or path to a JSON file.
    #[arg(long)]
    pub ops: String,
    /// Full revision token returned by the previous read or apply.
    #[arg(long)]
    pub base: String,
    /// Record text edits in .docx files as tracked changes. Other edits apply directly.
    #[arg(long)]
    pub track: bool,
}

#[derive(Debug, Clone, Args)]
pub struct FileArguments {
    pub file: PathBuf,
}

#[derive(Debug, Clone, Args)]
pub struct GuideArguments {
    /// Format name: docx, xlsx, pptx, pdf, or text.
    pub format: String,
    /// Specific operation name to inspect.
    pub op: Option<String>,
}

impl Command {
    /// The files that the command names, seen from this folder.
    #[must_use]
    pub fn rooted(mut self, folder: &Path) -> Self {
        let file = match &mut self {
            Self::New(arguments) => {
                arguments.from = arguments.from.take().map(|from| folder.join(from));
                &mut arguments.file
            }
            Self::Apply(arguments) => {
                if !is_json(&arguments.ops) {
                    arguments.ops = folder.join(&arguments.ops).display().to_string();
                }
                &mut arguments.file
            }
            Self::Read(arguments) => &mut arguments.file,
            Self::Check(arguments) | Self::Selection(arguments) => &mut arguments.file,
            Self::Guide(_) => return self,
        };
        *file = folder.join(&file);
        self
    }
}

const TEXT_EXTENSIONS: [&str; 6] = ["txt", "json", "yaml", "yml", "toml", "xml"];

pub fn formats() -> Formats {
    let office = Formats::default()
        .with("docx", Docx)
        .with("xlsx", Xlsx)
        .with("pptx", Pptx)
        .with("pdf", Pdf);
    TEXT_EXTENSIONS
        .into_iter()
        .fold(office, |formats, extension| formats.with(extension, Plain))
}

#[derive(Clone, Copy)]
enum Kind {
    Docx,
    Xlsx,
    Pptx,
    Pdf,
    Text,
}

impl Kind {
    fn named(extension: &str) -> Option<Self> {
        Some(match extension.to_ascii_lowercase().as_str() {
            "docx" => Self::Docx,
            "xlsx" => Self::Xlsx,
            "pptx" => Self::Pptx,
            "pdf" => Self::Pdf,
            extension if TEXT_EXTENSIONS.contains(&extension) => Self::Text,
            _ => return None,
        })
    }

    fn of(path: &Path) -> Result<Self, Failed> {
        path.extension()
            .and_then(|extension| Self::named(extension.to_str()?))
            .ok_or_else(|| {
                Failed::Says(
                    "This command takes .docx, .xlsx, .pptx and .pdf files, and text files such as \
                     .txt, .json, .yaml, .yml, .toml and .xml."
                        .to_owned(),
                )
            })
    }

    fn query(self, place: Option<&str>) -> Result<Value, Failed> {
        Ok(match self {
            Self::Docx => json!({ "kind": "read", "block": place }),
            Self::Xlsx => json!(Query::Read(xlsx::Part::named(place))),
            Self::Pptx => json!({ "kind": "read", "slide": place }),
            Self::Pdf => json!({
                "kind": "read",
                "page": place.and_then(|page| page.parse::<u32>().ok()),
            }),
            Self::Text => {
                let (from, to) = place.map_or(Ok((None, None)), lines_of)?;
                json!({ "kind": "read", "from": from, "to": to })
            }
        })
    }

    fn change(self, ops: &Value, track: bool, author: &str) -> Value {
        match self {
            Self::Docx => json!({ "kind": "ops", "track": track, "author": author, "ops": ops }),
            _ => json!({ "kind": "ops", "ops": ops }),
        }
    }

    fn guide(self) -> &'static str {
        match self {
            Self::Docx => docx::GUIDE,
            Self::Xlsx => xlsx::GUIDE,
            Self::Pptx => pptx::GUIDE,
            Self::Pdf => pdf::GUIDE,
            Self::Text => plain::GUIDE,
        }
    }
}

fn lines_of(place: &str) -> Result<(Option<usize>, Option<usize>), Failed> {
    let number = |text: &str| text.trim().parse::<usize>().ok().filter(|line| *line > 0);
    let lines = match place.split_once('-') {
        Some((from, "")) => number(from).map(|from| (Some(from), None)),
        Some((from, to)) => number(from)
            .zip(number(to))
            .filter(|(from, to)| from <= to)
            .map(|(from, to)| (Some(from), Some(to))),
        None => number(place).map(|line| (Some(line), Some(line))),
    };
    lines.ok_or_else(|| {
        Failed::Says(format!(
            "{place} names no lines. Give a line or lines, such as 12, 10-20 or 10-."
        ))
    })
}

fn is_json(ops: &str) -> bool {
    ops.trim_start().starts_with(['[', '{'])
}

async fn parse_ops(ops: String) -> Result<Value, Failed> {
    let source = if is_json(&ops) {
        ops
    } else {
        tokio::task::spawn_blocking(move || read_text(Path::new(&ops)))
            .await
            .map_err(std::io::Error::other)??
    };
    let parsed: Value = serde_json::from_str(&source)
        .map_err(|error| Failed::Says(format!("The ops are not JSON: {error}")))?;
    Ok(if parsed.is_array() {
        parsed
    } else {
        Value::Array(vec![parsed])
    })
}

fn guide(format: &str, op: Option<&str>) -> Result<String, Failed> {
    let kind = match format.trim_start_matches('.') {
        "text" => Some(Kind::Text),
        extension => Kind::named(extension),
    };
    let guide = kind.map(Kind::guide).ok_or_else(|| {
        Failed::Says(format!(
            "There is no format {format}. Use docx, xlsx, pptx, pdf or text."
        ))
    })?;
    let Some(op) = op else {
        return Ok(guide.to_owned());
    };
    // An op starts at the margin, and what belongs to it is indented.
    let mut here = false;
    let mut text = String::new();
    for line in guide.split_inclusive('\n') {
        if !line.starts_with(' ') {
            here = line.split(':').next() == Some(op);
        }
        if here {
            text.push_str(line);
        }
    }
    if text.is_empty() {
        return Err(Failed::Says(format!("The format {format} has no op {op}.")));
    }
    Ok(text)
}

fn new_file(file: &Path, from: Option<&Path>) -> Result<String, Failed> {
    let exists = || Failed::Says(format!("The file {} exists.", file.display()));
    if file.try_exists()? {
        return Err(exists());
    }
    let source = from.map(read_text).transpose()?;
    let extension = from
        .and_then(Path::extension)
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let bytes = match Kind::of(file)? {
        Kind::Docx => docx::new_file(source.as_deref()),
        Kind::Xlsx => xlsx::new_file(source.as_deref().map(|text| (extension.as_str(), text))),
        Kind::Pptx => pptx::new_file(source.as_deref()),
        Kind::Pdf | Kind::Text => {
            Err("This command makes .docx, .xlsx and .pptx files.".to_owned())
        }
    }
    .map_err(Failed::Says)?;
    publish_new(file, &bytes, None).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => exists(),
        _ => Failed::Io(error),
    })?;
    Ok(format!("Made {}.\n", file.display()))
}

fn read_text(path: &Path) -> Result<String, Failed> {
    if !std::fs::metadata(path)?.is_file() {
        return Err(Failed::Says(format!("{} is not a file.", path.display())));
    }
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MOST_TEXT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MOST_TEXT {
        return Err(Failed::Says(format!(
            "{} is larger than {} MB.",
            path.display(),
            MOST_TEXT / 1024 / 1024
        )));
    }
    Ok(text)
}

type Seats = HashMap<(String, PathBuf), Arc<tokio::sync::Mutex<Option<Seat>>>>;

fn lock(seats: &Mutex<Seats>) -> MutexGuard<'_, Seats> {
    seats.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn forget_idle(seats: Weak<Mutex<Seats>>) {
    let mut every = tokio::time::interval(FORGET_EVERY);
    loop {
        every.tick().await;
        let Some(seats) = seats.upgrade() else {
            return;
        };
        let mut seats = lock(&seats);
        seats.retain(|_, slot| {
            let Some(idle) = Arc::get_mut(slot) else {
                return true;
            };
            idle.get_mut()
                .as_ref()
                .is_some_and(|seat| !seat.is_closed() && seat.used_at.elapsed() < SEAT_KEPT)
        });
        if seats.is_empty() {
            return;
        }
    }
}

pub struct Agents {
    documents: Documents,
    seats: Arc<Mutex<Seats>>,
}

impl Agents {
    pub fn new(documents: Documents) -> Self {
        Self {
            documents,
            seats: Arc::default(),
        }
    }

    async fn seat(
        &self,
        viewer: &Viewer,
        path: &Path,
    ) -> Result<OwnedMappedMutexGuard<Option<Seat>, Seat>, Failed> {
        Kind::of(path)?;
        let path = documents::real_path(path).await?;
        let slot = {
            let mut seats = lock(&self.seats);
            if seats.is_empty() {
                tokio::spawn(forget_idle(Arc::downgrade(&self.seats)));
            }
            Arc::clone(seats.entry((viewer.id.clone(), path.clone())).or_default())
        };
        let mut vacant = match OwnedMutexGuard::try_map(slot.lock_owned().await, |slot| {
            slot.as_mut()
                .filter(|seat| seat.viewer == *viewer && !seat.is_closed())
        }) {
            Ok(seat) => return Ok(seat),
            Err(slot) => slot,
        };
        *vacant = None;
        let seat = Seat::open(&self.documents, &path, viewer.clone()).await?;
        Ok(OwnedMutexGuard::map(vacant, |slot| slot.insert(seat)))
    }

    pub async fn run(&self, viewer: &Viewer, command: Command) -> Result<String, Failed> {
        let answer = match command {
            Command::New(arguments) => {
                return tokio::task::spawn_blocking(move || {
                    new_file(&arguments.file, arguments.from.as_deref())
                })
                .await
                .map_err(std::io::Error::other)?;
            }
            Command::Guide(arguments) => {
                return guide(&arguments.format, arguments.op.as_deref());
            }
            Command::Read(arguments) => {
                let query = Kind::of(&arguments.file)?.query(arguments.place.as_deref())?;
                let mut seat = self.seat(viewer, &arguments.file).await?;
                let (rev, content) = seat.query(query).await?;
                let mut answer = json!({ "rev": rev, "content": content });
                if !seat.can_edit {
                    answer["readOnly"] = json!(true);
                }
                answer
            }
            Command::Check(arguments) => {
                let mut seat = self.seat(viewer, &arguments.file).await?;
                let (rev, problems) = seat.query(json!({ "kind": "check" })).await?;
                json!({ "rev": rev, "problems": problems })
            }
            Command::Apply(arguments) => {
                let kind = Kind::of(&arguments.file)?;
                let ops = parse_ops(arguments.ops).await?;
                let change = kind.change(&ops, arguments.track, &viewer.name);
                let mut seat = self.seat(viewer, &arguments.file).await?;
                json!({ "rev": seat.apply(&arguments.base, change).await? })
            }
            Command::Selection(arguments) => {
                let mut seat = self.seat(viewer, &arguments.file).await?;
                json!({ "people": seat.people().await? })
            }
        };
        let mut text = serde_json::to_string_pretty(&answer).unwrap_or_default();
        text.push('\n');
        Ok(text)
    }
}

#[cfg(test)]
mod tests;
