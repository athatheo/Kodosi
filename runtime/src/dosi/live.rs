//! The words that another computer writes now, before they are in the log.

use std::{collections::HashSet, mem::discriminant};

use super::{DosiBody, DosiItem, DosiLive, DosiToolStatus, conversation::MAX_TEXT_BYTES};

pub(super) const MAX_LIVE_ITEMS: usize = 32;

pub(super) const fn growing(body: &DosiBody) -> Option<&String> {
    match body {
        DosiBody::Text {
            text, live: true, ..
        }
        | DosiBody::Reasoning {
            text, live: true, ..
        } => Some(text),
        _ => None,
    }
}

pub(super) const fn growing_mut(body: &mut DosiBody) -> Option<&mut String> {
    match body {
        DosiBody::Text {
            text, live: true, ..
        }
        | DosiBody::Reasoning {
            text, live: true, ..
        } => Some(text),
        _ => None,
    }
}

pub(super) const fn unfinished(body: &DosiBody) -> bool {
    growing(body).is_some()
        || matches!(
            body,
            DosiBody::Tool {
                status: DosiToolStatus::Running,
                ..
            }
        )
}

/// Returns the changes and whether a message was withdrawn. Validate every suffix before
/// applying any of them, so a failed update needs no rollback or copy of the old replies.
pub(super) fn take(shown: &mut Vec<DosiItem>, live: DosiLive) -> Option<(Vec<DosiItem>, bool)> {
    if live.items.len() > MAX_LIVE_ITEMS || live.retracted.len() > MAX_LIVE_ITEMS {
        return None;
    }
    let ids = live.items.iter().map(|entry| &entry.item.id);
    let distinct = ids.chain(&live.retracted).collect::<HashSet<_>>();
    if distinct.len() != live.items.len() + live.retracted.len() {
        return None;
    }
    let mut changed = Vec::new();
    let mut added = 0;
    for entry in live.items {
        let mut item = entry.item;
        if item.turn != live.turn || !unfinished(&item.body) {
            return None;
        }
        let known = shown.iter().find(|old| old.id == item.id);
        if let Some(from) = entry.from {
            let old = known?;
            let had = growing(&old.body)?;
            if old.turn != live.turn
                || discriminant(&old.body) != discriminant(&item.body)
                || had.len() != usize::try_from(from).ok()?
            {
                return None;
            }
            growing_mut(&mut item.body)?.insert_str(0, had);
        }
        if growing(&item.body).is_some_and(|text| text.len() > MAX_TEXT_BYTES) {
            return None;
        }
        if known != Some(&item) {
            added += usize::from(known.is_none());
            changed.push(item);
        }
    }
    // A missing item can be finished but not yet in the log. Only explicit withdrawals
    // remove text, and only from this turn's unfinished items.
    let keep = |item: &DosiItem| {
        !live.retracted.contains(&item.id)
            || item.turn != live.turn
            || growing(&item.body).is_none()
    };
    let remaining = shown.iter().filter(|item| keep(item)).count();
    if remaining + added > MAX_LIVE_ITEMS {
        return None;
    }
    let removed = remaining != shown.len();
    if removed {
        shown.retain(keep);
    }
    for item in &changed {
        if let Some(old) = shown.iter_mut().find(|old| old.id == item.id) {
            old.clone_from(item);
        } else {
            shown.push(item.clone());
        }
    }
    Some((changed, removed))
}
