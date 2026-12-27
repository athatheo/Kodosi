//! The canvas beside a session: what stands on it, and what people and agents ask of it.

use kodosi_protocol_derive::Checked;
use serde::{Deserialize, Serialize};

use crate::pipe::{BROWSER_PIPE, ENCODED_PART_BYTES, SCREEN_PIPE};

#[cfg(feature = "host")]
mod host;
pub mod view;

#[cfg(feature = "host")]
pub(crate) use host::*;

pub const MOST_ITEMS: usize = 20;
/// What a person can send can also be shown.
pub const MOST_FILE_BYTES: u64 = crate::files::MOST_FILE_BYTES as u64;
pub const MOST_PATHS: usize = MOST_ITEMS;
const MOST_TABS: usize = 10;
const MOST_ID: usize = 64;
const MOST_TITLE: usize = 512;
pub(crate) const MOST_URL: usize = 512;
pub(crate) const MOST_KEY: usize = 1024;
const MOST_NAME: usize = 512;
const MOST_PROBLEM: usize = 1024;
const MOST_SIDE: u32 = 4096;
const MOST_TEXT: usize = 1024 * 1024;
/// One request to another computer holds so many numbers.
pub(crate) const MOST_ERASED: usize = 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Canvas {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[check(at_most(MOST_ITEMS), each_one)]
    pub items: Vec<CanvasItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub browser: Option<CanvasBrowser>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<CanvasScreen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub code: Option<CodeTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub open: Option<CanvasOpen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub change: Option<CanvasOpen>,
    /// The things that people drew on, for as long as a stroke is left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[check(at_most(MOST_ITEMS + 1), each_one)]
    pub marks: Vec<CanvasMarks>,
    /// What had changed by then came back with the session after a start, so it is new to nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[check(bounded(MOST_KEY))]
    pub home: String,
}

/// An agent can point to a location. Each viewer keeps their own navigation history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CodeTarget {
    #[serde(default)]
    pub at: u64,
    #[check(directory)]
    pub root: String,
    #[check(bounded(12))]
    pub kind: String,
    #[check(bounded(MOST_KEY))]
    pub path: Option<String>,
    #[check(bounded(64))]
    pub commit: Option<String>,
    pub from: Option<u32>,
    pub to: Option<u32>,
    /// Optional zero-based UTF-16 offsets within one line. The end is exclusive.
    pub start_column: Option<u32>,
    pub end_column: Option<u32>,
    #[check(bounded(3))]
    pub side: Option<String>,
    #[serde(default)]
    pub staged: bool,
    #[check(bounded(128))]
    pub agent: Option<String>,
    #[check(bounded(128))]
    pub version: Option<String>,
}

pub(crate) fn full_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn code_path(path: &str) -> bool {
    !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|name| {
            !matches!(name, "" | "." | "..")
                && !name.eq_ignore_ascii_case(".git")
                && !(cfg!(windows) && name.ends_with(['.', ' ']))
        })
}

impl CodeTarget {
    pub(crate) fn valid(&self) -> bool {
        let path = self.path.as_deref();
        let kind = match self.kind.as_str() {
            "open" => {
                path.is_none()
                    && self.commit.is_none()
                    && !self.staged
                    && self.side.is_none()
                    && self.version.is_none()
            }
            "file" => {
                path.is_some() && self.commit.is_none() && !self.staged && self.side.is_none()
            }
            "diff" => self.commit.is_none(),
            "commit" => !self.staged && self.commit.as_deref().is_some_and(full_oid),
            _ => false,
        };
        kind && path.is_none_or(code_path)
            && matches!(self.side.as_deref(), None | Some("old" | "new"))
            && match (self.from, self.to) {
                (Some(a), Some(b)) => path.is_some() && a > 0 && a <= b,
                (None, None) => true,
                _ => false,
            }
            && match (self.start_column, self.end_column) {
                (Some(start), Some(end)) => {
                    self.kind == "file"
                        && self.from.is_some()
                        && self.from == self.to
                        && start < end
                        && self.version.as_ref().is_some_and(|v| !v.is_empty())
                }
                (None, None) => true,
                _ => false,
            }
    }
}

impl Canvas {
    pub(crate) fn holds(&self, key: &str) -> bool {
        match key {
            BROWSER_PIPE => self.browser.is_some(),
            SCREEN_PIPE => self.screen.is_some(),
            crate::pipe::CODE_PIPE => self.code.is_some(),
            key => self.items.iter().any(|item| item.key == key),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CanvasView {
    opened_at: Option<u64>,
    browser: bool,
    screen: Option<CanvasScreen>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasOpen {
    #[check(bounded(MOST_KEY))]
    pub key: String,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasMarks {
    #[check(bounded(MOST_KEY))]
    pub key: String,
    /// When somebody began to draw there, the last time that nobody had the marks open before.
    pub at: u64,
    /// Somebody has them open now.
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasItem {
    #[check(bounded(MOST_KEY))]
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check(bounded(MOST_KEY))]
    pub recovered_path: Option<String>,
    #[check(bounded(MOST_NAME), given)]
    pub name: String,
    pub kind: CanvasKind,
    /// The display needs a rendered page distinct from the original file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_preview: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<DocumentView>,
    pub revision: u64,
    pub bytes: u64,
    pub changed: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum CanvasKind {
    Page,
    Picture,
    Pdf,
    Document,
    Sheet,
    Presentation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum DocumentView {
    Docx,
    Xlsx,
    Pptx,
    Pdf,
    Text,
}

impl DocumentView {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Pptx => "pptx",
            Self::Pdf => "pdf",
            Self::Text => "text",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasBrowser {
    pub state: BrowserState,
    pub changed: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[check(at_most(MOST_TABS), each_one)]
    pub tabs: Vec<BrowserTab>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub getting: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub doing: Option<BrowserDoing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub highlight: Option<BrowserHighlight>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub last: Option<BrowserAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check(words_for_people(MOST_PROBLEM))]
    pub problem: Option<crate::text::Text>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_sign_ins: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum BrowserState {
    Starting,
    Awake,
    #[default]
    Asleep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserTab {
    #[check(bounded(MOST_ID))]
    pub id: String,
    #[check(bounded(MOST_TITLE))]
    pub title: String,
    #[check(bounded(MOST_URL))]
    pub url: String,
    pub active: bool,
}

/// What an agent did last in the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserAction {
    #[check(bounded(MOST_ID))]
    pub agent: String,
    #[check(bounded(256))]
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserDoing {
    #[check(bounded(MOST_ID))]
    pub agent: String,
    pub kind: BrowserDoingKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub point: Option<BrowserPoint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum BrowserDoingKind {
    Open,
    Click,
    Type,
    Scroll,
    Read,
    Wait,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(deny_unknown_fields)]
pub struct BrowserPoint {
    #[check(up_to(MOST_SIDE))]
    pub x: u32,
    #[check(up_to(MOST_SIDE))]
    pub y: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserHighlight {
    #[check(bounded(MOST_ID), given)]
    pub agent: String,
    #[check(up_to(MOST_SIDE))]
    pub x: u32,
    #[check(up_to(MOST_SIDE))]
    pub y: u32,
    #[check(up_to(MOST_SIDE), not_zero)]
    pub width: u32,
    #[check(up_to(MOST_SIDE), not_zero)]
    pub height: u32,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CanvasRequest {
    Desktop {
        #[check]
        intent: crate::desktop::DesktopIntent,
    },
    /// A part of a file, or of its preview: the page that shows it, or a copy of a picture that fits into a note.
    /// For the browser, a part of a picture of what it shows as the first part is read.
    Read {
        #[check(bounded(MOST_KEY))]
        key: String,
        preview: bool,
        revision: u64,
        offset: u64,
    },
    /// Puts a file of the session's computer on the canvas, as a link in a chat or a terminal names it.
    Show {
        #[check(bounded(crate::links::MOST_CHARACTERS))]
        link: String,
    },
    Remove {
        #[check(at_most(MOST_ITEMS), bounded(MOST_KEY))]
        keys: Vec<String>,
    },
    Trash {
        #[check(bounded(MOST_KEY))]
        key: String,
    },
    Act {
        action: BrowserAct,
    },
    /// Takes strokes off a sheet that an agent has now.
    Erase {
        #[check(bounded(MOST_KEY))]
        key: String,
        #[check(bounded(MOST_ID))]
        sheet: String,
        #[check(at_most(MOST_ERASED))]
        #[specta(type = Vec<u64>)]
        strokes: Vec<notes::StrokeId>,
    },
    ShowScreen,
}

impl CanvasRequest {
    /// Takes the control of a computer, hands it back or ends it.
    pub(crate) const fn changes_control(&self) -> bool {
        use crate::desktop::DesktopIntent::{LiveStart, Resume, Stop};
        matches!(
            self,
            Self::Desktop {
                intent: Stop { .. } | LiveStart { .. } | Resume { .. },
            }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasScreen {
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "do",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum BrowserAct {
    Wake,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(
    tag = "answer",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CanvasAnswer {
    Desktop {
        #[check]
        state: crate::desktop::DesktopState,
    },
    /// Goes only to the command that asked, never to another computer.
    DesktopTool {
        #[check(that(|_| false, "this answer stays on its computer"))]
        result: crate::desktop::DesktopReply,
    },
    Done,
    Text {
        #[check(that(|text| text.len() <= MOST_TEXT, "the answer is too long"))]
        text: String,
        code: i32,
    },
    Part {
        #[check(that(|total| *total <= MOST_FILE_BYTES * 4, "the file is too long"))]
        total: u64,
        #[check(that(|data| data.len() <= ENCODED_PART_BYTES, "this part is too long"))]
        data: String,
    },
    /// The file changed. This is what it is now.
    Stale {
        revision: u64,
    },
    /// What the person asked to see, or gave, is on the canvas.
    Shown {
        #[check(bounded(MOST_KEY))]
        key: String,
    },
}

impl Canvas {
    pub(crate) fn view(&self) -> CanvasView {
        CanvasView {
            opened_at: self.open.as_ref().map(|open| open.at),
            browser: self.browser.is_some(),
            screen: self.screen,
        }
    }
}

/// Whether the browser of a canvas opens an address that begins like this one.
pub(crate) fn opens(address: &str) -> bool {
    let start = address.get(..8).unwrap_or(address).to_ascii_lowercase();
    ["http://", "https://", "file://"]
        .iter()
        .any(|scheme| start.starts_with(scheme))
}

pub fn is_address(word: &str) -> bool {
    opens(word) && word.len() <= MOST_URL && !word.chars().any(char::is_control)
}

pub fn view_of(path: &std::path::Path) -> Option<DocumentView> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "docx" => DocumentView::Docx,
        "xlsx" => DocumentView::Xlsx,
        "pptx" => DocumentView::Pptx,
        "pdf" => DocumentView::Pdf,
        "txt" | "json" | "yaml" | "yml" | "toml" | "xml" => DocumentView::Text,
        _ => return None,
    })
}

/// What the canvas shows a file as, by its ending. With another ending, or none, it can still be a text.
pub fn kind_of(path: &std::path::Path) -> Option<CanvasKind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" | "md" | "markdown" | "txt" | "log" | "csv" | "tsv" | "json" | "yaml"
        | "yml" | "toml" | "xml" | "diff" | "patch" => CanvasKind::Page,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" => CanvasKind::Picture,
        "pdf" => CanvasKind::Pdf,
        "docx" | "doc" | "odt" | "rtf" | "pages" => CanvasKind::Document,
        "xlsx" | "xls" | "ods" | "numbers" => CanvasKind::Sheet,
        "pptx" | "ppt" | "odp" | "key" => CanvasKind::Presentation,
        _ => return None,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum BrowserCopyScope {
    Site(String),
    All,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserSource {
    pub name: String,
    pub browser: String,
    pub protected: bool,
}

/// The shared browser of this computer, for the settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStatus {
    pub sources: Vec<BrowserSource>,
    pub sites: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub getting: Option<u8>,
    pub form_predictions: bool,
    pub cross_site_cookies: bool,
    pub adblock: bool,
    pub excluded_hosts: Vec<String>,
}
