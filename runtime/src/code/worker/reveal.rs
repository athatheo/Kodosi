//! Validate a display request using the same snapshots and Git patches as the viewer.

use super::{Folder, files};
use crate::{Error, canvas::CodeTarget};

/// Resolve the phrase locally. The canvas receives only the position and
/// snapshot version, so stale coordinates cannot point at unrelated text.
fn locate_text(target: &mut CodeTarget, source: &str, phrase: &str) -> crate::Result<()> {
    if phrase.is_empty() || phrase.contains(['\n', '\r']) {
        return Err(Error::Invalid(
            "Use nonempty text from a single line.".into(),
        ));
    }
    let mut found = None;
    for (index, line) in source.lines().enumerate() {
        let number = index as u32 + 1;
        if target.from.is_some_and(|from| number < from) {
            continue;
        }
        if target.to.is_some_and(|to| number > to) {
            break;
        }
        if let Some(offset) = line.find(phrase) {
            // rfind also detects overlapping matches on the same line.
            if found.is_some() || line.rfind(phrase) != Some(offset) {
                return Err(Error::Invalid(
                    "That text occurs more than once. Narrow the search with --lines or include more text.".into(),
                ));
            }
            found = Some((number, line[..offset].encode_utf16().count() as u32));
        }
    }
    let (number, start) = found.ok_or_else(|| {
        Error::Invalid("No exact match. Check the text, capitalization and line range.".into())
    })?;
    target.from = Some(number);
    target.to = Some(number);
    target.start_column = Some(start);
    target.end_column = Some(start + phrase.encode_utf16().count() as u32);
    Ok(())
}

/// Only one continuous range of lines on the requested side can be marked.
/// Git omits a count of one. A zero count has no line at its anchor.
fn contains_range(patch: &str, side: &str, from: u32, to: u32) -> bool {
    patch
        .lines()
        .filter_map(|line| {
            let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
            let (old, new) = ranges.split_once(" +")?;
            let range = if side == "old" { old } else { new };
            let (start, count) = range.split_once(',').unwrap_or((range, "1"));
            Some((start.parse::<u32>().ok()?, count.parse::<u32>().ok()?))
        })
        .any(|(start, count)| from >= start && to >= from && to - start < count)
}

pub(crate) async fn prepare_reveal(
    target: &mut CodeTarget,
    phrase: Option<&str>,
) -> crate::Result<()> {
    if target.kind == "open" {
        return Ok(());
    }
    let folder = Folder::new((&target.root).into())?;
    let Some(path) = target.path.as_deref() else {
        if target.commit.is_none()
            && !folder
                .has_changes(target.staged)
                .await
                .map_err(reveal_error)?
        {
            return Err(Error::Invalid(
                if target.staged {
                    "There are no staged changes to show."
                } else {
                    "There are no unstaged changes to show. Use --staged for staged changes."
                }
                .to_owned(),
            ));
        }
        return Ok(());
    };
    if target.kind == "file" {
        let file = folder.snapshot(path).map_err(reveal_error)?;
        let text = files::source(&file.bytes).map_err(reveal_error)?;
        if let Some(to) = target.to {
            let count = text.lines().count();
            if to as usize > count {
                return Err(Error::Invalid(format!(
                    "Line {to} is outside this file. Check --lines or omit it to open the file."
                )));
            }
        }
        let version = folder.version(path, &file.bytes);
        if let Some(phrase) = phrase {
            locate_text(target, text, phrase)?;
        }
        target.version = Some(version);
        return Ok(());
    }
    let diff = folder
        .diff(path, target.staged, target.commit.as_deref(), None)
        .await
        .map_err(reveal_error)?;
    let patch = diff["patch"].as_str().unwrap_or_default();
    if patch.is_empty() {
        let message = if target.commit.is_some() {
            "This commit has no changes for that path. Check --path or omit it to show the commit."
        } else if target.staged {
            "This file has no staged changes. Omit --staged to show unstaged changes."
        } else {
            "This file has no unstaged changes. Use --staged for staged changes or kodosi ide file to show the file."
        };
        return Err(Error::Invalid(message.to_owned()));
    }
    if let Some((from, to)) = target.from.zip(target.to) {
        let side = target.side.as_deref().unwrap_or("new");
        if diff["truncated"] == true || !contains_range(patch, side, from, to) {
            return Err(Error::Invalid(format!(
                "Choose lines in one visible hunk on the {side} side. Check --side and --lines or omit --lines to show the diff."
            )));
        }
    }
    target.version = diff["version"]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Ok(())
}

fn reveal_error(code: &str) -> Error {
    let message = match code {
        "busy" => return Error::Busy,
        "tooLarge" => "This file is too large to open in the IDE.",
        "binary" => "Choose a UTF-8 text file.",
        "changed" => "The file changed. Check the lines and try again.",
        "git" => "Git could not read these changes. Check the checkout and path.",
        _ => "Choose a regular file in this checkout.",
    };
    Error::Invalid(message.to_owned())
}
