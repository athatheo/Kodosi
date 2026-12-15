use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    body::Body,
    book::{MOST_UNPACKED, PageEntry},
    edit::{Changes, EditBase},
};

pub const MOST_FRAME_BYTES: usize = 256 * 1024;
/// One logical recovery edit can carry a full stored unit in `restore` plus a full unit in `change`.
pub const MOST_EDIT_BYTES: usize = 2 * MOST_UNPACKED + 64 * 1024;
pub const MOST_EDIT_PARTS: u16 = 96;
pub(crate) const MOST_VIEW_PART_BYTES: usize = 1024 * 1024;
pub(crate) const MOST_VIEW_PARTS: usize = 256;
pub const MOST_FILE_BYTES: usize = 22 * 1024;
pub(crate) const MOST_PAGES: usize = 128;
pub(crate) const MOST_NAME_CHARS: usize = 80;
pub(crate) const MOST_CATEGORY_CHARS: usize = 40;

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

/// Why what the person writes stays on this device for now.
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
        view: String,
        leaf: String,
    },
    Edit {
        view: String,
        leaf: String,
        seq: u32,
        epoch: String,
        base: EditBase,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        restore: Option<Changes>,
        change: Changes,
    },
    EditPart {
        view: String,
        leaf: String,
        seq: u32,
        epoch: String,
        index: u16,
        total: u16,
        part: String,
    },
    Pages {
        view: String,
        base: u32,
        pages: Vec<PageEntry>,
        #[serde(default)]
        #[ts(optional)]
        categories: Option<Vec<String>>,
    },
    PutFile {
        view: String,
        id: String,
        name: String,
        mime: String,
        size: u64,
        data: String,
    },
    GetFile {
        view: String,
        id: String,
    },
    Artwork(ArtworkRequest),
    DropFile {
        id: String,
    },
    Search {
        view: String,
        query: String,
    },
    Close {
        view: String,
    },
    /// Words from outside the notebook, which go at the end of a day.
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
    Book {
        to: String,
        epoch: String,
        rev: u32,
        pages: Vec<PageEntry>,
        categories: Vec<String>,
        days: Vec<DayEntry>,
        leaves: Vec<LeafState>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        previews: Option<BTreeMap<String, LeafSummary>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        week: Option<String>,
        full: bool,
        reach: Reach,
        unsent: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        oversized: Option<String>,
    },
    Week {
        to: String,
        monday: String,
        leaves: Vec<LeafState>,
        deferred: Vec<String>,
    },
    Leaf {
        leaf: String,
        rev: u32,
        body: Body,
    },
    Saved {
        to: String,
        epoch: String,
        leaf: String,
        seq: u32,
        rev: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        body: Option<Body>,
    },
    Rebase {
        to: String,
        leaf: String,
        seq: u32,
        epoch: String,
        rev: u32,
        body: Body,
        seen: u32,
    },
    Full {
        to: String,
        leaf: String,
        seq: u32,
        epoch: String,
        seen: u32,
        rev: u32,
        body: Body,
    },
    MissingFiles {
        to: String,
        leaf: String,
        seq: u32,
        epoch: String,
        seen: u32,
        rev: u32,
        body: Body,
    },
    Pages {
        rev: u32,
        pages: Vec<PageEntry>,
        categories: Vec<String>,
    },
    Days {
        days: Vec<DayEntry>,
    },
    File {
        to: String,
        id: String,
        name: String,
        mime: String,
        size: u64,
        data: String,
    },
    FileSaved {
        to: String,
        id: String,
        ok: bool,
    },
    Gallery {
        to: String,
        request: u32,
        items: Vec<Artwork>,
    },
    Artwork {
        to: String,
        request: u32,
        data: Option<String>,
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
    Sync {
        reach: Reach,
        unsent: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        oversized: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    };

    use super::*;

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
        std::fs::write(
            fresh.join("limits.ts"),
            format!(
                "// This file was generated from libs/notes/crates/notes/src/contract.rs. Do not edit this file manually.\n\nexport const MOST_CATEGORY_CHARS = {MOST_CATEGORY_CHARS};\nexport const MOST_EDIT_BYTES = {MOST_EDIT_BYTES};\nexport const MOST_EDIT_PARTS = {MOST_EDIT_PARTS};\nexport const MOST_FILE_BYTES = {MOST_FILE_BYTES};\nexport const MOST_FRAME_BYTES = {MOST_FRAME_BYTES};\nexport const MOST_NAME_CHARS = {MOST_NAME_CHARS};\nexport const MOST_PAGES = {MOST_PAGES};\nexport const MOST_VIEW_PART_BYTES = {MOST_VIEW_PART_BYTES};\nexport const MOST_VIEW_PARTS = {MOST_VIEW_PARTS};\n"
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
