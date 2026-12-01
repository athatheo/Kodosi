//! The JSON messages exchanged between a view and the notebook.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{body::Body, book::PageEntry, ink::Ink};

/// The longest message, in bytes of UTF-8, that a view sends to the notebook.
pub const MOST_FRAME_BYTES: usize = 256 * 1024;
pub(crate) const MOST_PAGES: usize = 64;
/// Longer names are cut, so that the list of pages always fits in its unit and in one message.
pub(crate) const MOST_NAME_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LeafState {
    pub leaf: String,
    pub rev: u32,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToNotes {
    /// A view became visible. `today` is the current date on the person's device. Views repeat
    /// this until it is answered.
    Open {
        view: String,
        today: String,
    },
    Week {
        view: String,
        monday: String,
    },
    /// The full text of a leaf after an edit made against revision `base`. Omitting `ink` leaves
    /// the drawings unchanged. If the view's previous edit was merged with someone else's change
    /// while the person kept writing, `was` carries the text that edit sent, which matches no
    /// revision. A view repeats an edit that got no answer, unchanged and with the same `seq`.
    Edit {
        view: String,
        leaf: String,
        seq: u32,
        base: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        was: Option<String>,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        ink: Option<BTreeMap<String, Ink>>,
    },
    Pages {
        view: String,
        base: u32,
        pages: Vec<PageEntry>,
    },
    Close {
        view: String,
    },
}

/// A message with `to` is addressed to that view only; one without it goes to every view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToView {
    Book {
        to: String,
        rev: u32,
        pages: Vec<PageEntry>,
        suggestions: Vec<String>,
        leaves: Vec<LeafState>,
        /// Whether the person's other devices are full; see `Room`.
        full: bool,
    },
    Week {
        to: String,
        monday: String,
        leaves: Vec<LeafState>,
    },
    /// A leaf changed, on this device or on another one.
    Leaf {
        leaf: String,
        rev: u32,
        body: Body,
    },
    /// The reply to the edit with this `seq`. `body` is set when the notebook now holds something
    /// other than what the view sent, because someone else changed the leaf in the meantime.
    Saved {
        to: String,
        leaf: String,
        seq: u32,
        rev: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        body: Option<Body>,
    },
    /// The edit was rejected because it would make the leaf's unit (the page, or the whole week
    /// of a day) too large to sync between devices; `body` is the leaf as it still stands.
    Full {
        to: String,
        leaf: String,
        seq: u32,
        rev: u32,
        body: Body,
    },
    Pages {
        rev: u32,
        pages: Vec<PageEntry>,
    },
    Suggestions {
        names: Vec<String>,
    },
    /// Whether the person's other devices have room for more of the notebook. While they are
    /// `full`, what the person writes stays on this device.
    Room {
        full: bool,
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

    /// The views build from the committed generated files, so a stale file is rewritten here and
    /// the test fails, so that the same commit includes the fresh one.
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
                "// This file was generated from notes/crates/notes/src/contract.rs. Do not edit this file manually.\n\nexport const MOST_FRAME_BYTES = {MOST_FRAME_BYTES};\nexport const MOST_NAME_CHARS = {MOST_NAME_CHARS};\nexport const MOST_PAGES = {MOST_PAGES};\n"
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
