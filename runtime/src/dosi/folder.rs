use std::{
    io::Read as _,
    path::{Path, PathBuf},
};

use super::conversation::clip;

/// The skills that come with Kodosi. Each start of the agent writes them again, so a person's own
/// version of one needs another name.
const READY_SKILLS: [(&str, &str); 6] = [
    (
        "kodosi-call-notes",
        include_str!("../../skills/kodosi-dosi/skills/kodosi-call-notes/SKILL.md"),
    ),
    (
        "kodosi-end-of-day",
        include_str!("../../skills/kodosi-dosi/skills/kodosi-end-of-day/SKILL.md"),
    ),
    (
        "kodosi-hand-off",
        include_str!("../../skills/kodosi-dosi/skills/kodosi-hand-off/SKILL.md"),
    ),
    (
        "kodosi-morning-brief",
        include_str!("../../skills/kodosi-dosi/skills/kodosi-morning-brief/SKILL.md"),
    ),
    (
        "kodosi-review-session",
        include_str!("../../skills/kodosi-dosi/skills/kodosi-review-session/SKILL.md"),
    ),
    (
        "kodosi-tidy-up",
        include_str!("../../skills/kodosi-dosi/skills/kodosi-tidy-up/SKILL.md"),
    ),
];
const MAX_SKILLS: usize = 60;
const MAX_SKILL_BYTES: u64 = 64 * 1024;
const MAX_DESCRIPTION_BYTES: usize = 240;

pub(super) const DEFAULT_INSTRUCTIONS: &str =
    include_str!("../../skills/kodosi-dosi/INSTRUCTIONS.md");
pub(crate) const SKILL: &str = include_str!("../../skills/kodosi-dosi/SKILL.md");

pub(super) fn path(home: &Path) -> PathBuf {
    home.join(".kodosi").join("dosi")
}

fn reference() -> &'static str {
    SKILL
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(SKILL, |(_, body)| body)
        .trim_start()
}

fn description(skill: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct FrontMatter {
        description: String,
    }
    let (open, rest) = skill.split_once('\n')?;
    if open.trim_end_matches('\r') != "---" {
        return None;
    }
    let mut end = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            let matter: FrontMatter = serde_yaml::from_str(&rest[..end]).ok()?;
            let words = matter
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            return (!words.is_empty()).then(|| clip(&words, MAX_DESCRIPTION_BYTES));
        }
        end += line.len();
    }
    None
}

/// The skills in Dosi's folder that say what they are for, as a section of its instructions.
fn skills(folder: &Path) -> String {
    let mut skills = std::fs::read_dir(folder.join("skills"))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let mut skill = String::new();
            std::fs::File::open(folder.join("skills").join(&name).join("SKILL.md"))
                .ok()?
                .take(MAX_SKILL_BYTES)
                .read_to_string(&mut skill)
                .ok()?;
            Some((description(&skill)?, name))
        })
        .map(|(description, name)| format!("- `skills/{name}/SKILL.md`: {description}"))
        .collect::<Vec<_>>();
    if skills.is_empty() {
        return String::new();
    }
    skills.sort();
    skills.truncate(MAX_SKILLS);
    format!(
        "## Your skills\n\nA skill holds the steps of one kind of work. When one fits the work, read its file first. What the user says now wins over a skill.\n\n{}\n\n",
        skills.join("\n")
    )
}

/// `memory` is the section of the lines that Dosi keeps about the person, or nothing.
pub(super) fn agents_file(folder: &Path, instructions: &str, memory: &str) -> String {
    format!(
        "{}\n\n{memory}{}{}",
        instructions.trim_end(),
        skills(folder),
        reference()
    )
}

pub(super) fn prepare(folder: &Path, instructions: &str, memory: &str) -> std::io::Result<()> {
    if let Some(parent) = folder.parent() {
        kodosi_os::fs::create_private_dir(parent)?;
    }
    kodosi_os::fs::create_private_dir(folder)?;
    for place in ["notes", "skills", "tools"] {
        kodosi_os::fs::create_private_dir(&folder.join(place))?;
    }
    for (name, skill) in READY_SKILLS {
        let place = folder.join("skills").join(name);
        kodosi_os::fs::create_private_dir(&place)?;
        write_if_changed(&place.join("SKILL.md"), skill)?;
    }
    let watching = folder.join("watching.md");
    if !watching.exists() {
        kodosi_os::fs::write_private(&watching, b"")?;
    }
    write_if_changed(
        &folder.join("AGENTS.md"),
        &agents_file(folder, instructions, memory),
    )?;
    write_if_changed(&folder.join("CLAUDE.md"), "@AGENTS.md\n")
}

fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    kodosi_os::fs::write_private(path, text.as_bytes())
}
