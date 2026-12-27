//! The manuals that Kodosi ships for agents. Each has a folder of its own, and an agent finds them
//! through its plugin or in Dosi's folder.

use std::{io, path::Path};

/// What an agent in a session has to know first.
pub(crate) const CONTEXT: &str = include_str!("../skills/kodosi/CONTEXT.md");
pub(crate) const KODOSI: &str = include_str!("../skills/kodosi/SKILL.md");
pub(crate) const IDE: &str = include_str!("../skills/kodosi-ide/SKILL.md");
pub(crate) const CANVAS: &str = include_str!("../skills/kodosi-canvas/SKILL.md");
pub(crate) const PAGE: &str = include_str!("../skills/kodosi-canvas/assets/page.html");
pub(crate) const DESKTOP: &str = include_str!("../skills/kodosi-desktop/SKILL.md");
pub(crate) const DOCUMENTS: &str = include_str!("../skills/kodosi-documents/SKILL.md");
pub(crate) const DRAWING: &str = include_str!("../skills/kodosi-drawing/SKILL.md");
pub(crate) const PENCIL: &str = include_str!("../../libs/notes/views/kit/src/ink/pencil.ts");
pub(crate) const MEETING: &str = include_str!("../skills/kodosi-call-notes/SKILL.md");

/// What every agent gets.
pub(crate) const FILES: [(&str, &str); 9] = [
    ("kodosi/SKILL.md", KODOSI),
    ("kodosi-canvas/SKILL.md", CANVAS),
    ("kodosi-ide/SKILL.md", IDE),
    ("kodosi-canvas/assets/page.html", PAGE),
    ("kodosi-desktop/SKILL.md", DESKTOP),
    ("kodosi-documents/SKILL.md", DOCUMENTS),
    ("kodosi-drawing/SKILL.md", DRAWING),
    ("kodosi-drawing/assets/pencil.ts", PENCIL),
    ("kodosi-call-notes/SKILL.md", MEETING),
];

/// Writes those of these files that are not there as they are.
pub(crate) fn put<'a>(
    folder: &Path,
    files: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> io::Result<()> {
    for (name, text) in files {
        let file = folder.join(name);
        if std::fs::read_to_string(&file).is_ok_and(|now| now == text) {
            continue;
        }
        if let Some(parent) = file.parent() {
            kodosi_os::fs::create_private_dir(parent)?;
        }
        kodosi_os::fs::write_private(&file, text.as_bytes())?;
    }
    Ok(())
}
