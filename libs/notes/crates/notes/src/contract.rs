use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    body::Body,
    book::{File, List, MOST_UNPACKED},
    edit::{Changes, EditBase},
    ink::Color,
};

/// A question brings its ink in one frame, and an app takes 2 MiB at once.
pub const MOST_FRAME_BYTES: usize = 1536 * 1024;
pub const MOST_EDIT_BYTES: usize = 2 * MOST_UNPACKED + 64 * 1024;
pub const MOST_EDIT_PARTS: u16 = 128;
pub(crate) const MOST_VIEW_PART_BYTES: usize = 1024 * 1024;
pub(crate) const MOST_VIEW_PARTS: usize = 256;
pub const MOST_FILE_BYTES: usize = 22 * 1024;
pub(crate) const MOST_PAGES: usize = 128;
pub(crate) const MOST_NAME_CHARS: usize = 80;
pub(crate) const MOST_CATEGORY_CHARS: usize = 40;
/// The letters that go to an agent at once.
pub const MOST_QUESTION_CHARS: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LeafState {
    pub leaf: String,
    pub rev: u32,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DayEntry {
    pub day: String,
    #[serde(flatten)]
    pub summary: LeafSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LeafSummary {
    pub title: String,
    pub preview: String,
    pub open_tasks: u32,
    pub has_ink: bool,
    pub has_files: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArtworkRequest {
    pub view: String,
    pub request: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Artwork {
    pub id: String,
    pub name: String,
    pub source: String,
}

/// An agent that a page can ask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Target {
    /// Another agent in the same session has another one.
    pub id: String,
    /// Where its chat is, unless it is Dosi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub session: Option<String>,
    /// Whose mark it has, unless it is Dosi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub agent: Option<String>,
    pub name: String,
    pub about: String,
    pub doing: Doing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Doing {
    Nothing,
    Works,
    /// It waits for the person.
    Waits,
    Finished,
}

/// What a page asks an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Question {
    pub view: String,
    /// The view names it.
    pub id: String,
    pub leaf: String,
    pub target: String,
    /// What the person asks.
    pub text: String,
    /// The name of the note, and what is written on it or on the part that the question is about.
    pub note: String,
    pub words: String,
    /// Whether the answer should be a sketch.
    pub sketch: bool,
    /// What it is about where that has more than words, from top to bottom: PNGs or JPEGs in base64.
    pub pictures: Vec<String>,
}

/// A question whose answer is not on its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Asked {
    pub id: String,
    pub leaf: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub session: Option<String>,
    /// The name of the agent.
    pub name: String,
    #[serde(flatten)]
    pub state: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Outcome {
    Working,
    /// Nobody answered it, so it can go out again.
    Failed {
        why: String,
    },
    /// The page cannot have the answer, so only the chat has it.
    InChat {
        why: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    Here,
    #[default]
    Synced,
    Offline,
    SignIn,
    Approval,
    Update,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SyncState {
    pub reach: Reach,
    pub unsent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub oversized: Option<String>,
}

/// What a view did to a page, against a state of it that both know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Edit {
    pub view: String,
    pub leaf: String,
    pub seq: u32,
    pub epoch: String,
    pub base: EditBase,
    /// Leads from the base back to what the view had when it wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub restore: Option<Changes>,
    pub change: Changes,
    /// What is in the attachments that the change brings to the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bytes: Option<BTreeMap<String, String>>,
}

/// A piece of an edit that is longer than one frame. The pieces come in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EditPart {
    pub view: String,
    pub leaf: String,
    pub seq: u32,
    pub epoch: String,
    pub index: u16,
    pub total: u16,
    pub part: String,
}

/// How the person left the tools of a page. It stays on the device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Tools {
    pub pens: [Pen; 3],
    /// Which of the pens writes.
    pub held: u8,
    pub eraser: Eraser,
    /// Whether the tool before comes back once something is erased.
    pub once: bool,
    /// Where the pens stand beside the page.
    pub side: Side,
    /// Whether an answer should be a sketch.
    pub sketch: bool,
    // Whether the person put the agent bar away.
    #[serde(default)]
    pub folded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Pen {
    pub tip: Tip,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<Color>,
    pub width: Width,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Tip {
    Pen,
    Fineliner,
    Marker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Width {
    Fine,
    Thin,
    Medium,
    Thick,
    Bold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Eraser {
    Small,
    Medium,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Book {
    pub to: String,
    pub epoch: String,
    pub rev: u32,
    #[serde(flatten)]
    pub list: List,
    pub days: Vec<DayEntry>,
    pub leaves: Vec<LeafState>,
    /// The pages that are not among the leaves.
    pub previews: BTreeMap<String, LeafSummary>,
    /// The week of today, when all of its days are among the leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub week: Option<String>,
    pub full: bool,
    #[serde(flatten)]
    pub sync: SyncState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tools: Option<Tools>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToNotes {
    Open {
        view: String,
        today: String,
    },
    Week {
        view: String,
        monday: String,
    },
    GetLeaf {
        leaf: String,
    },
    Edit(Edit),
    EditPart(EditPart),
    Pages {
        view: String,
        epoch: String,
        base: u32,
        #[serde(flatten)]
        list: List,
    },
    GetFile {
        view: String,
        id: String,
    },
    Artwork(ArtworkRequest),
    Ask(Question),
    /// The words and the picture are here still. The page says who gets them now.
    AskAgain {
        id: String,
        target: String,
    },
    /// Nobody needs the question any more.
    AskDone {
        id: String,
    },
    /// Takes an answer off its page again. The page had it from `rev` on.
    TakeOff {
        leaf: String,
        rev: u32,
    },
    Search {
        view: String,
        query: String,
    },
    Tools(Tools),
    Close {
        view: String,
    },
    Add {
        day: String,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToView {
    Part {
        id: u32,
        index: usize,
        total: usize,
        part: String,
    },
    Book(Book),
    Week {
        to: String,
        monday: String,
        leaves: Vec<LeafState>,
        deferred: Vec<String>,
    },
    Leaf(LeafState),
    Saved {
        to: String,
        epoch: String,
        leaf: String,
        seq: u32,
        rev: u32,
        /// The page, when it is not what the view sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        body: Option<Body>,
        /// An attachment came back without its bytes, so it was left out.
        #[serde(default)]
        lost: bool,
    },
    /// The edit changed nothing: there is no room for it, or its base is not known any more.
    Refused {
        to: String,
        epoch: String,
        leaf: String,
        seq: u32,
        full: bool,
        rev: u32,
        body: Body,
        /// The last edit of this view that is in the page.
        seen: u32,
    },
    Pages {
        epoch: String,
        rev: u32,
        /// The view whose list this answers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        by: Option<String>,
        #[serde(flatten)]
        list: List,
    },
    Days {
        days: Vec<DayEntry>,
    },
    File {
        to: String,
        id: String,
        #[serde(flatten)]
        file: File,
    },
    Gallery {
        to: String,
        request: u32,
        items: Vec<Artwork>,
    },
    Artwork {
        to: String,
        request: u32,
        file: Option<File>,
    },
    Targets {
        targets: Vec<Target>,
        /// Whom the person asked last, if that one can be asked now.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        last: Option<String>,
    },
    /// Every question that some page waits for, the oldest first.
    Asks {
        asks: Vec<Asked>,
    },
    /// An agent answered, and the page has that from `rev` on.
    Answered {
        leaf: String,
        rev: u32,
        name: String,
    },
    FileChanged {
        id: String,
    },
    SearchResult {
        to: String,
        query: String,
        leaves: Vec<String>,
    },
    Room {
        full: bool,
    },
    Sync(SyncState),
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    };

    use super::*;
    use crate::sheet::{FromSheet, MOST_SHEET_BYTES, ToSheet};

    const GENERATED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../views/contract/src/generated"
    );

    fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_path_buf();
                    found.insert(name, std::fs::read(&path).unwrap());
                }
            }
        }
        found
    }

    #[test]
    fn the_views_have_the_contract_from_here() {
        let fresh = std::env::temp_dir().join(format!("notes-contract-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&fresh));
        let config = ts_rs::Config::new()
            .with_large_int("number")
            .with_out_dir(&fresh);
        ToNotes::export_all(&config).unwrap();
        ToView::export_all(&config).unwrap();
        ToSheet::export_all(&config).unwrap();
        FromSheet::export_all(&config).unwrap();
        std::fs::write(
            fresh.join("limits.ts"),
            format!(
                "// This file was generated from libs/notes/crates/notes/src/contract.rs. Do not edit this file manually.\n\nexport const MOST_CATEGORY_CHARS = {MOST_CATEGORY_CHARS};\nexport const MOST_EDIT_PARTS = {MOST_EDIT_PARTS};\nexport const MOST_FILE_BYTES = {MOST_FILE_BYTES};\nexport const MOST_FRAME_BYTES = {MOST_FRAME_BYTES};\nexport const MOST_NAME_CHARS = {MOST_NAME_CHARS};\nexport const MOST_PAGES = {MOST_PAGES};\nexport const MOST_QUESTION_CHARS = {MOST_QUESTION_CHARS};\nexport const MOST_SHEET_BYTES = {MOST_SHEET_BYTES};\n"
            ),
        )
        .unwrap();
        let wanted = files(&fresh);
        drop(std::fs::remove_dir_all(&fresh));
        let generated = Path::new(GENERATED);
        if files(generated) == wanted {
            return;
        }
        drop(std::fs::remove_dir_all(generated));
        for (name, bytes) in &wanted {
            let path = generated.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        panic!(
            "the views had an old contract; it is written again in {GENERATED}, for this commit"
        );
    }
}
