use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

use super::{
    ChatBody, ChatNote, ChatPicture, ChatSnapshot, ChatTool, ToolDetail, ToolKind, ToolState,
    TurnEnd,
};

const MOST: usize = 64 * 1024;
const HEAD: usize = 12 * 1024;
const MOST_TARGET: usize = 200;

pub(crate) fn transcript(chat: &ChatSnapshot, folders: &[PathBuf]) -> Option<String> {
    let agent = chat
        .facts
        .agent
        .as_deref()
        .and_then(crate::agents::Agent::named)
        .map_or("Agent", crate::agents::Agent::label);
    let mut text = String::new();
    for item in &chat.items {
        match &item.body {
            ChatBody::Person {
                text: words,
                by,
                relay,
                handoff,
                pictures,
                files,
                ..
            } => {
                let person = by.as_ref().map_or("User", |by| by.name.as_str());
                match (relay, handoff) {
                    (Some(relay), _) if relay.count > 1 => paragraph(
                        &mut text,
                        &format!(
                            "{} messages in {} from {}.",
                            relay.count, relay.project, relay.person
                        ),
                    ),
                    (Some(relay), _) if !relay.agent_label.is_empty() => {
                        let owner = if relay.person.is_empty() {
                            "your agent".to_owned()
                        } else {
                            format!("agent of {}", relay.person)
                        };
                        let place = if relay.session.is_empty() {
                            format!("{} ({owner})", relay.agent_label)
                        } else {
                            format!("{} ({}, {owner})", relay.agent_label, relay.session)
                        };
                        let who = if relay.project.is_empty() {
                            place
                        } else {
                            format!("{place} in {}", relay.project)
                        };
                        paragraph(&mut text, &format!("{who}: {words}"));
                    }
                    (Some(relay), _) => {
                        let who = if relay.project.is_empty() {
                            relay.person.clone()
                        } else {
                            format!("{} in {}", relay.person, relay.project)
                        };
                        paragraph(&mut text, &format!("{who}: {words}"));
                    }
                    (None, Some(handoff)) if words.is_empty() => paragraph(
                        &mut text,
                        &format!("{person} handed over the work of {}.", handoff.name),
                    ),
                    _ => paragraph(&mut text, &format!("{person}: {words}")),
                }
                pictured(&mut text, pictures, folders, "sent");
                for file in files {
                    let kept = file_of(&file.name, folders);
                    let kept =
                        kept.map_or_else(|| file.name.clone(), |kept| kept.display().to_string());
                    step_words(&mut text, &format!("(sent a file: {kept})"));
                }
            }
            ChatBody::Text { text: words, .. } => {
                paragraph(&mut text, &format!("{agent}: {words}"));
            }
            ChatBody::Reasoning { .. } | ChatBody::Sources { .. } | ChatBody::CanvasFile { .. } => {
            }
            ChatBody::Pictures {
                pictures: shown,
                text: about,
            } => {
                if !about.is_empty() {
                    paragraph(&mut text, &format!("{agent}, pictures: {about}"));
                }
                pictured(&mut text, shown, folders, "showed");
            }
            ChatBody::Tool { tool } => {
                match &tool.detail {
                    Some(ToolDetail::Plan { text: plan }) if !plan.is_empty() => {
                        paragraph(&mut text, &format!("{agent}, plan: {plan}"));
                    }
                    _ => step(&mut text, tool),
                }
                pictured(&mut text, &tool.pictures, folders, "got");
            }
            ChatBody::Turn { end, .. } => match end {
                TurnEnd::Done => {}
                TurnEnd::Stopped => step_words(&mut text, "(stopped)"),
                TurnEnd::Failed => step_words(&mut text, "(failed)"),
                TurnEnd::Refused => step_words(&mut text, "(not allowed)"),
            },
            ChatBody::Note { note } => match note {
                ChatNote::Compacted => step_words(&mut text, "(it compacted the conversation)"),
                ChatNote::Reverted => {
                    step_words(&mut text, "(conversation reverted, file changes remain)")
                }
                ChatNote::SignedOut => step_words(&mut text, "(signed out)"),
                ChatNote::Recap { text: recap } => {
                    paragraph(&mut text, &format!("{agent}, recap: {recap}"));
                }
                ChatNote::Failed { error, .. } => {
                    step_words(&mut text, &format!("(failed: {error})"));
                }
            },
        }
    }
    if text.is_empty() {
        return None;
    }
    if text.len() <= MOST {
        return Some(text);
    }
    let head_cap = text.floor_char_boundary(HEAD);
    let head_end = text[..head_cap]
        .rfind("\n\n")
        .filter(|&at| at >= HEAD / 2)
        .or_else(|| text[..head_cap].rfind('\n').filter(|&at| at >= HEAD / 2))
        .unwrap_or(head_cap);
    let tail_floor = text.ceil_char_boundary(text.len() - (MOST - HEAD));
    let tail_start = text[tail_floor..]
        .find('\n')
        .filter(|&offset| offset < 256)
        .map_or(tail_floor, |offset| tail_floor + offset + 1);
    let omitted_kb = tail_start.saturating_sub(head_end).div_ceil(1024);
    let head = text[..head_end].trim_end();
    let tail = text[tail_start..].trim_start_matches('\n');
    Some(format!(
        "{head}\n\n(… middle of conversation omitted: ~{omitted_kb} KB …)\n\n{tail}"
    ))
}

fn pictured(text: &mut String, shown: &[ChatPicture], folders: &[PathBuf], did: &str) {
    for picture in shown {
        match file_of(&picture.name, folders) {
            Some(file) => step_words(text, &format!("({did} a picture: {})", file.display())),
            None => step_words(text, &format!("({did} a picture)")),
        }
    }
}

fn file_of(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let name = Path::new(name);
    let own = name.file_name().filter(|own| *own == name.as_os_str())?;
    folders
        .iter()
        .map(|folder| folder.join(own))
        .find(|file| file.is_file())
}

fn paragraph(text: &mut String, words: &str) {
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(words.trim_end());
}

fn step_words(text: &mut String, words: &str) {
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str("  ");
    text.push_str(words);
}

fn step(text: &mut String, tool: &ChatTool) {
    let verb = match tool.kind {
        ToolKind::Command => "ran",
        ToolKind::Read => "read",
        ToolKind::Edit => "changed",
        ToolKind::Write => "wrote",
        ToolKind::Search => "searched",
        ToolKind::Web => "fetched",
        ToolKind::Agent => "helper",
        ToolKind::Skill => "skill",
        ToolKind::Question => "asked",
        ToolKind::Plan => "plan",
        ToolKind::Other => tool.name.as_str(),
    };
    let target = match &tool.detail {
        Some(ToolDetail::Command { command, .. }) => command.lines().next().unwrap_or_default(),
        _ => tool.target.as_str(),
    };
    let mut line = format!(
        "{verb} {}",
        &target[..target.floor_char_boundary(MOST_TARGET)]
    );
    if let Some(ToolDetail::Change { added, removed, .. }) = &tool.detail {
        let _ = write!(line, " (+{added} -{removed})");
    }
    match tool.state {
        ToolState::Failed => line.push_str(" (failed)"),
        ToolState::Denied => line.push_str(" (not allowed)"),
        ToolState::Stopped => line.push_str(" (stopped)"),
        ToolState::Asking => line.push_str(" (waits for an answer)"),
        ToolState::Preparing | ToolState::Running | ToolState::Done => {}
    }
    step_words(text, line.trim_end());
}
