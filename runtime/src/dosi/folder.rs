use std::{
    io::Read as _,
    path::{Path, PathBuf},
};

use super::conversation::clip;

/// The skills that come with Kodosi. Each start of the agent writes them again, so a person's own
/// version of one needs another name.
const READY_SKILLS: [(&str, &str); 10] = [
    ("kodosi", crate::agents::SKILL),
    ("kodosi-canvas", crate::agents::CANVAS_SKILL),
    ("kodosi-documents", crate::agents::DOCUMENTS_SKILL),
    ("kodosi-dosi", SKILL),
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
/// Cap each user-authored section and the combined provider argv so built-in rules and limits stay
/// intact within OS command-line limits (including Windows's 32 KiB CreateProcess cap).
const MAX_INLINE_SECTION_BYTES: usize = 8 * 1024;
const MAX_SYSTEM_PROMPT_BYTES: usize = 24 * 1024;
const LEGACY_AGENTS_MARKER: &str = "# Kodosi CLI reference for Dosi";

pub(super) const BUILTIN: &str = include_str!("../../skills/kodosi-dosi/BUILTIN.md");
pub(super) const DEFAULT_SOUL: &str = include_str!("../../skills/kodosi-dosi/SOUL.md");
pub(super) const DEFAULT_MEMORY: &str = "# Memory\n";
pub(super) const DEFAULT_AGENTS: &str = include_str!("../../skills/kodosi-dosi/AGENTS.md");
pub(crate) const SKILL: &str = include_str!("../../skills/kodosi-dosi/SKILL.md");
pub(super) const SOUL_FILE: &str = "SOUL.md";
pub(super) const MEMORY_FILE: &str = "MEMORY.md";

pub(super) fn path(home: &Path) -> PathBuf {
    home.join(".kodosi").join("dosi")
}

pub(super) fn has_memory_content(text: &str) -> bool {
    let trimmed = text.trim();
    let rest = trimmed
        .strip_prefix("# Memory")
        .or_else(|| trimmed.strip_prefix("# memory"))
        .map_or(trimmed, str::trim);
    !rest.is_empty()
}

fn inline_section(text: &str, file: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= MAX_INLINE_SECTION_BYTES {
        return trimmed.to_owned();
    }
    format!(
        "{}\n\n(Truncated for length; read `{file}` in your workspace for the full text.)",
        &trimmed[..trimmed.floor_char_boundary(MAX_INLINE_SECTION_BYTES)]
    )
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
pub(super) fn skills(folder: &Path) -> String {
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
        "## Your skills\n\nEach skill is a guide for a recurring kind of work. When one fits, read its file first; what the user says now wins over a skill.\n\n{}",
        skills.join("\n")
    )
}

/// Assembles the always-on non-file system/developer prompt injected directly into the provider.
pub(super) fn system_prompt(folder: &Path, soul: &str, memory: &str) -> String {
    system_prompt_with_skills(soul, memory, &skills(folder))
}

pub(super) fn system_prompt_with_skills(soul: &str, memory: &str, skills: &str) -> String {
    let mut parts = Vec::new();
    let soul = inline_section(soul, SOUL_FILE);
    if !soul.is_empty() {
        parts.push(soul);
    }
    parts.push(BUILTIN.trim().to_owned());
    if has_memory_content(memory) {
        let memory = inline_section(memory, MEMORY_FILE);
        parts.push(format!("## Memory (MEMORY.md)\n\n{memory}"));
    }
    let used: usize = parts.iter().map(String::len).sum::<usize>() + parts.len().saturating_mul(2);
    let room = MAX_SYSTEM_PROMPT_BYTES.saturating_sub(used);
    if !skills.is_empty() && room > 0 {
        if skills.len() <= room {
            parts.push(skills.to_owned());
        } else {
            let note = "\n\n(More skills are listed in `skills/` inside your workspace.)";
            let keep = room.saturating_sub(note.len());
            if keep > 0 {
                let cut = skills[..skills.floor_char_boundary(keep)]
                    .rfind('\n')
                    .unwrap_or_else(|| skills.floor_char_boundary(keep));
                parts.push(format!("{}{note}", &skills[..cut]));
            }
        }
    }
    parts.join("\n\n")
}

pub(super) fn prepare(
    folder: &Path,
    soul: Option<&str>,
    memory: Option<&str>,
) -> std::io::Result<()> {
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
    let canvas_assets = folder.join("skills").join("kodosi-canvas").join("assets");
    kodosi_os::fs::create_private_dir(&canvas_assets)?;
    write_if_changed(&canvas_assets.join("page.html"), crate::agents::PAGE)?;

    let watching = folder.join("watching.md");
    if !watching.exists() {
        kodosi_os::fs::write_private(&watching, b"")?;
    }
    let agents = folder.join("AGENTS.md");
    let legacy_agents = std::fs::read_to_string(&agents)
        .ok()
        .is_some_and(|current| current.contains(LEGACY_AGENTS_MARKER));
    if !agents.exists() || legacy_agents {
        kodosi_os::fs::write_private(&agents, DEFAULT_AGENTS.as_bytes())?;
    }
    let claude = folder.join("CLAUDE.md");
    if !claude.exists() {
        kodosi_os::fs::write_private(&claude, b"@AGENTS.md\n")?;
    }
    if let Some(soul) = soul {
        write_if_changed(&folder.join(SOUL_FILE), soul)?;
    }
    if let Some(memory) = memory {
        write_if_changed(&folder.join(MEMORY_FILE), memory)?;
    }
    Ok(())
}

fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    kodosi_os::fs::write_private(path, text.as_bytes())
}
