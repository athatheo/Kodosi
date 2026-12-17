use std::sync::LazyLock;

use base64::{
    DecodeSliceError, Engine as _,
    engine::{Simd, general_purpose::PAD},
};
use serde::{Deserialize, Serialize};

#[cfg(feature = "host")]
mod actor;
#[cfg(feature = "host")]
mod attach;
#[cfg(feature = "host")]
mod browser;
#[cfg(feature = "host")]
mod engine;
#[cfg(feature = "host")]
mod files;
#[cfg(feature = "host")]
mod page;
#[cfg(feature = "host")]
pub(crate) mod pipe;
#[cfg(feature = "host")]
mod place;
#[cfg(feature = "host")]
mod render;
#[cfg(feature = "host")]
pub(crate) mod screen;
#[cfg(all(test, feature = "host"))]
mod tests;
#[cfg(feature = "host")]
mod viewers;

#[cfg(feature = "host")]
pub(crate) use actor::{
    CanvasHandle, CanvasServices, SavedCanvas, Show, close_left, keep_profiles,
};
#[cfg(feature = "host")]
pub(crate) use browser::{BrowserCommand, answer_alone, answers_alone};
#[cfg(feature = "host")]
pub(crate) use files::MOST_PAGE_SOURCE;
#[cfg(feature = "host")]
pub(crate) use place::Place;
#[cfg(feature = "host")]
pub(crate) use viewers::Viewers;

pub const MOST_ITEMS: usize = 20;
pub const MOST_FILE_BYTES: u64 = 32 * 1024 * 1024;
pub const PART_BYTES: usize = 256 * 1024;
pub(crate) const ENCODED_PART_BYTES: usize = PART_BYTES.div_ceil(3) * 4;
pub(crate) static BASE64: LazyLock<Simd> = LazyLock::new(|| Simd::standard(PAD));
pub(crate) const BROWSER_PIPE: &str = "browser";
pub(crate) const SCREEN_PIPE: &str = "screen";
pub(crate) const PIPE_QUEUE: usize = 64;
pub(crate) const MOST_PIPE_FRAME: usize = 64 * 1024 * 1024;
pub const MOST_PATHS: usize = MOST_ITEMS;
pub const MOST_ARGUMENTS: usize = 512;
const MOST_TABS: usize = 10;
const MOST_TITLE: usize = 512;
const MOST_URL: usize = 512;
const MOST_KEY: usize = 1024;
const MOST_NAME: usize = 512;
const MOST_PROBLEM: usize = 1024;
const MOST_SIDE: u32 = 4096;
const MOST_TEXT: usize = 1024 * 1024;

pub(crate) fn append_part(
    data: &str,
    bytes: &mut Vec<u8>,
    limit: usize,
) -> Result<(), DecodeSliceError> {
    let start = bytes.len();
    if data.len() > ENCODED_PART_BYTES || start > limit {
        return Err(DecodeSliceError::OutputSliceTooSmall);
    }
    let space = base64::decoded_len_estimate(data.len())
        .min(PART_BYTES)
        .min(limit - start);
    bytes.resize(start + space, 0);
    let decoded = BASE64.decode_slice(data, &mut bytes[start..]);
    bytes.truncate(start + decoded.as_ref().copied().unwrap_or_default());
    decoded.map(|_| ())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Canvas {
    pub sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<CanvasItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<CanvasBrowser>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<CanvasScreen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<CanvasOpen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<CanvasOpen>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub home: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CanvasView {
    opened_at: Option<u64>,
    browser: bool,
    screen: Option<CanvasScreen>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasOpen {
    pub key: String,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasItem {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovered_path: Option<String>,
    pub name: String,
    pub kind: CanvasKind,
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

#[derive(Debug)]
pub struct PipeEnds {
    pub sender: tokio::sync::mpsc::Sender<Vec<u8>>,
    pub receiver: tokio::sync::mpsc::Receiver<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasBrowser {
    pub state: BrowserState,
    pub changed: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<BrowserTab>,
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub getting: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<BrowserDoing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<BrowserHighlight>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<BrowserAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<crate::text::Text>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_sign_ins: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum BrowserState {
    Starting,
    Awake,
    Asleep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserTab {
    pub id: String,
    pub title: String,
    pub url: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserAction {
    pub agent: String,
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserDoing {
    pub agent: String,
    pub kind: BrowserDoingKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct BrowserPoint {
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserHighlight {
    pub agent: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CanvasRequest {
    Desktop {
        intent: crate::desktop::DesktopIntent,
    },
    Read {
        key: String,
        revision: u64,
        offset: u64,
    },
    Remove {
        keys: Vec<String>,
    },
    Trash {
        key: String,
    },
    Act {
        action: BrowserAct,
    },
    ShowScreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanvasScreen {
    pub shared: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScreenAccess {
    pub screen: bool,
    pub input: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ScreenShown {
    Screen,
    Window { words: String },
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "answer",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CanvasAnswer {
    Desktop {
        state: crate::desktop::DesktopState,
    },
    DesktopTool {
        result: crate::desktop::DesktopReply,
    },
    Done,
    Text {
        text: String,
        code: i32,
    },
    Part {
        key: String,
        name: String,
        kind: CanvasKind,
        revision: u64,
        offset: u64,
        total: u64,
        data: String,
    },
    Stale {
        key: String,
        revision: u64,
    },
    Attached {
        key: String,
    },
}

impl Canvas {
    #[cfg(feature = "host")]
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
            && self.browser.is_none()
            && self.screen.is_none()
            && self.desktop_revision.is_none()
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.items.len() <= MOST_ITEMS
            && bounded(&self.home, MOST_KEY)
            && self.items.iter().all(CanvasItem::is_valid)
            && self.browser.as_ref().is_none_or(CanvasBrowser::is_valid)
            && [&self.open, &self.change]
                .into_iter()
                .flatten()
                .all(|mark| bounded(&mark.key, MOST_KEY))
    }

    pub(crate) fn view(&self) -> CanvasView {
        CanvasView {
            opened_at: self.open.as_ref().map(|open| open.at),
            browser: self.browser.is_some(),
            screen: self.screen,
        }
    }
}

impl CanvasItem {
    fn is_valid(&self) -> bool {
        bounded(&self.key, MOST_KEY)
            && self
                .recovered_path
                .as_ref()
                .is_none_or(|path| bounded(path, MOST_KEY))
            && bounded(&self.name, MOST_NAME)
            && !self.name.is_empty()
    }
}

impl CanvasBrowser {
    fn is_valid(&self) -> bool {
        self.tabs.len() <= MOST_TABS
            && self.tabs.iter().all(|tab| {
                bounded(&tab.id, 64)
                    && bounded(&tab.title, MOST_TITLE)
                    && bounded(&tab.url, MOST_URL)
            })
            && self.doing.as_ref().is_none_or(|doing| {
                bounded(&doing.agent, 64)
                    && doing
                        .point
                        .is_none_or(|point| point.x <= MOST_SIDE && point.y <= MOST_SIDE)
            })
            && self.highlight.as_ref().is_none_or(|highlight| {
                !highlight.agent.is_empty()
                    && bounded(&highlight.agent, 64)
                    && highlight.x <= MOST_SIDE
                    && highlight.y <= MOST_SIDE
                    && highlight.width > 0
                    && highlight.height > 0
                    && highlight.width <= MOST_SIDE
                    && highlight.height <= MOST_SIDE
            })
            && self
                .last
                .as_ref()
                .is_none_or(|last| bounded(&last.agent, 64) && bounded(&last.words, 256))
            && self
                .problem
                .as_ref()
                .is_none_or(|problem| bounded(&problem.to_string(), MOST_PROBLEM))
    }
}

impl CanvasRequest {
    pub(crate) fn is_valid(&self) -> bool {
        match self {
            Self::Desktop { intent } => intent.valid(),
            Self::Read { key, .. } | Self::Trash { key } => bounded(key, MOST_KEY),
            Self::Remove { keys } => {
                keys.len() <= MOST_ITEMS && keys.iter().all(|key| bounded(key, MOST_KEY))
            }
            Self::Act {
                action: BrowserAct::Wake,
            }
            | Self::ShowScreen => true,
        }
    }
}

impl CanvasAnswer {
    pub(crate) fn is_valid(&self) -> bool {
        match self {
            Self::Desktop { state } => state.valid(),
            Self::DesktopTool { .. } => false,
            Self::Done => true,
            Self::Text { text, .. } => text.len() <= MOST_TEXT,
            Self::Part {
                key,
                name,
                offset,
                total,
                data,
                ..
            } => {
                bounded(key, MOST_KEY)
                    && bounded(name, MOST_NAME)
                    && *total <= MOST_FILE_BYTES * 4
                    && offset <= total
                    && data.len() <= ENCODED_PART_BYTES
            }
            Self::Stale { key, .. } | Self::Attached { key } => bounded(key, MOST_KEY),
        }
    }
}

fn bounded(text: &str, most: usize) -> bool {
    text.len() <= most && !text.contains('\0')
}

pub fn is_address(word: &str) -> bool {
    let lower = word.get(..8).unwrap_or(word).to_ascii_lowercase();
    ["http://", "https://", "file://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        && bounded(word, MOST_URL)
        && !word.chars().any(char::is_control)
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
