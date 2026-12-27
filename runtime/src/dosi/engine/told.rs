//! What this computer told of the words that it writes, so that another device that asks again gets
//! only what is new.

use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
};

use crate::dosi::{
    DosiItem, DosiLive,
    live::{growing, growing_mut},
};

const VERSIONS: usize = 256;

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn version(turn: &str, items: &[&DosiItem], retracted: &[String]) -> u64 {
    hash((turn, items, retracted))
}

/// How far a text was at a version.
struct Mark {
    id: String,
    bytes: usize,
    hash: u64,
}

#[derive(Default)]
pub(super) struct Told {
    versions: VecDeque<(u64, Vec<Mark>)>,
}

impl Told {
    pub(super) fn note(&mut self, version: u64, live: &DosiLive) {
        let last = self.versions.back();
        if last.is_some_and(|(last, _)| *last == version) {
            return;
        }
        let marks = live.items.iter().filter_map(|entry| {
            let text = growing(&entry.item.body)?;
            Some(Mark {
                id: entry.item.id.clone(),
                bytes: text.len(),
                hash: hash(text),
            })
        });
        self.versions.push_back((version, marks.collect()));
        self.versions.retain_back(VERSIONS);
    }

    /// Leaves out the words that a device with this version has.
    pub(super) fn since(&self, after: Option<u64>, mut live: DosiLive) -> DosiLive {
        let mut versions = self.versions.iter().rev();
        let Some((_, marks)) = versions.find(|(version, _)| Some(*version) == after) else {
            return live;
        };
        for entry in &mut live.items {
            let Some(text) = growing_mut(&mut entry.item.body) else {
                continue;
            };
            let known = marks.iter().find(|mark| {
                let had = text.get(..mark.bytes);
                mark.id == entry.item.id && had.is_some_and(|had| hash(had) == mark.hash)
            });
            if let Some(mark) = known
                && let Ok(from) = u32::try_from(mark.bytes)
            {
                text.drain(..mark.bytes);
                entry.from = Some(from);
            }
        }
        live
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dosi::{DosiBody, DosiLiveItem, live::take};

    fn text(id: &str, text: &str) -> DosiItem {
        DosiItem {
            id: id.to_owned(),
            turn: "turn".to_owned(),
            at: 1,
            body: DosiBody::Text {
                text: text.to_owned(),
                live: true,
                emotion: None,
            },
            computer: None,
        }
    }

    fn live(items: Vec<DosiItem>) -> DosiLive {
        DosiLive {
            turn: "turn".to_owned(),
            retracted: Vec::new(),
            items: items
                .into_iter()
                .map(|item| DosiLiveItem { item, from: None })
                .collect(),
        }
    }

    #[test]
    fn a_device_that_names_a_version_gets_only_the_words_after_it_and_shows_the_full_text() {
        let mut book = Told::default();
        let first = live(vec![text("a", "Two of your ")]);
        let version = version(&first.turn, &[&first.items[0].item], &first.retracted);
        book.note(version, &first);
        let mut shown = Vec::new();
        let (changed, removed) = take(&mut shown, book.since(None, first)).unwrap();
        assert_eq!(changed.len(), 1);
        assert!(!removed);

        let second = live(vec![text("a", "Two of your sessions wait. Ναι.")]);
        let part = book.since(Some(version), second);
        assert_eq!(part.items[0].from, Some(12));
        assert_eq!(
            part.items[0].item.body,
            DosiBody::Text {
                text: "sessions wait. Ναι.".to_owned(),
                live: true,
                emotion: None,
            }
        );
        let (changed, removed) = take(&mut shown, part).unwrap();
        assert!(!removed);
        assert_eq!(changed, vec![text("a", "Two of your sessions wait. Ναι.")]);
        assert_eq!(shown, vec![text("a", "Two of your sessions wait. Ναι.")]);
    }

    #[test]
    fn a_retracted_message_disappears_but_a_finished_message_waits_for_the_log() {
        let mut shown = vec![text("a", "Withdrawn"), text("b", "Finished")];
        let mut update = live(vec![text("c", "Still writing")]);
        update.retracted.push("a".to_owned());
        let (changed, removed) = take(&mut shown, update.clone()).unwrap();
        assert!(removed);
        assert_eq!(changed, [text("c", "Still writing")]);
        assert_eq!(shown, [text("b", "Finished"), text("c", "Still writing")]);
        assert_eq!(take(&mut shown, update), Some((Vec::new(), false)));
    }

    #[test]
    fn a_bad_suffix_cannot_apply_a_partial_update_or_change_the_kind_of_an_item() {
        let mut shown = vec![text("a", "Two"), text("b", "Three")];
        let before = shown.clone();
        let mut update = live(vec![text("a", " more"), text("b", " more")]);
        update.items[0].from = Some(3);
        update.items[1].from = Some(4);
        assert!(take(&mut shown, update.clone()).is_none());
        assert_eq!(shown, before);
        update.items[1].from = Some(5);
        update.items[1].item.body = DosiBody::Reasoning {
            text: " more".into(),
            live: true,
            seconds: None,
        };
        assert!(take(&mut shown, update).is_none());
        assert_eq!(shown, before);
        let repeated = live(vec![text("a", "Updated"), text("a", "Repeated")]);
        assert!(take(&mut shown, repeated).is_none());
        let mut bad = live(vec![text("b", " more")]);
        bad.retracted.push("a".to_owned());
        bad.items[0].from = Some(2);
        assert!(take(&mut shown, bad.clone()).is_none());
        bad.retracted.push("b".to_owned());
        bad.items[0].from = Some(5);
        assert!(take(&mut shown, bad).is_none());
        assert_eq!(shown, before);
    }
}
