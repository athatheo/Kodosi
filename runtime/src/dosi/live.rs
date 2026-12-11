#[cfg(feature = "host")]
use std::collections::VecDeque;
#[cfg(feature = "host")]
use std::hash::{DefaultHasher, Hash, Hasher};

use super::{DosiBody, DosiItem, DosiLive, DosiLiveItem, DosiToolStatus, conversation};

pub(super) const MAX_LIVE_ITEMS: usize = 32;
#[cfg(feature = "host")]
const VERSIONS: usize = 256;

#[cfg(feature = "host")]
fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

const fn growing(body: &DosiBody) -> Option<&String> {
    match body {
        DosiBody::Text { text, live: true }
        | DosiBody::Reasoning {
            text, live: true, ..
        } => Some(text),
        _ => None,
    }
}

const fn growing_mut(body: &mut DosiBody) -> Option<&mut String> {
    match body {
        DosiBody::Text { text, live: true }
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

#[cfg(feature = "host")]
struct Mark {
    id: String,
    bytes: usize,
    hash: u64,
}

#[cfg(feature = "host")]
#[derive(Default)]
pub(super) struct Book {
    versions: VecDeque<(u64, Vec<Mark>)>,
}

#[cfg(feature = "host")]
impl Book {
    pub(super) fn note(&mut self, live: Option<&DosiLive>) -> u64 {
        let Some(live) = live else {
            return 0;
        };
        let version = serde_json::to_string(live).map_or(0, hash);
        if self
            .versions
            .back()
            .is_none_or(|(last, _)| *last != version)
        {
            let marks = live
                .items
                .iter()
                .filter_map(|entry| {
                    growing(&entry.item.body).map(|text| Mark {
                        id: entry.item.id.clone(),
                        bytes: text.len(),
                        hash: hash(text),
                    })
                })
                .collect();
            self.versions.push_back((version, marks));
            if self.versions.len() > VERSIONS {
                self.versions.pop_front();
            }
        }
        version
    }

    pub(super) fn since(&self, after: Option<u64>, mut live: DosiLive) -> DosiLive {
        let Some((_, marks)) = after.and_then(|after| {
            self.versions
                .iter()
                .rev()
                .find(|(version, _)| *version == after)
        }) else {
            return live;
        };
        for entry in &mut live.items {
            let Some(text) = growing_mut(&mut entry.item.body) else {
                continue;
            };
            let known = marks.iter().find(|mark| {
                mark.id == entry.item.id
                    && text
                        .get(..mark.bytes)
                        .is_some_and(|had| hash(had) == mark.hash)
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

pub(super) fn take(shown: &mut Vec<DosiItem>, live: DosiLive) -> Option<Vec<DosiItem>> {
    if live.items.len() > MAX_LIVE_ITEMS {
        return None;
    }
    let mut next = shown.clone();
    let mut changed = Vec::new();
    for DosiLiveItem { mut item, from } in live.items {
        if item.turn != live.turn || !unfinished(&item.body) {
            return None;
        }
        let place = next.iter().position(|known| known.id == item.id);
        if let Some(from) = from {
            let had = growing(&next.get(place?)?.body)?;
            let rest = growing_mut(&mut item.body)?;
            if had.len() != usize::try_from(from).ok()? {
                return None;
            }
            rest.insert_str(0, had);
        }
        if growing(&item.body).is_some_and(|text| text.len() > conversation::MAX_TEXT_BYTES) {
            return None;
        }
        match place {
            Some(place) if next[place] == item => {}
            Some(place) => {
                next[place] = item.clone();
                changed.push(item);
            }
            None if next.len() < MAX_LIVE_ITEMS => {
                next.push(item.clone());
                changed.push(item);
            }
            None => return None,
        }
    }
    *shown = next;
    Some(changed)
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    fn text(id: &str, text: &str) -> DosiItem {
        DosiItem {
            id: id.to_owned(),
            turn: "turn".to_owned(),
            at: 1,
            body: DosiBody::Text {
                text: text.to_owned(),
                live: true,
            },
            computer: None,
        }
    }

    fn live(items: Vec<DosiItem>) -> DosiLive {
        DosiLive {
            turn: "turn".to_owned(),
            items: items
                .into_iter()
                .map(|item| DosiLiveItem { item, from: None })
                .collect(),
        }
    }

    #[test]
    fn a_device_that_names_a_version_gets_only_the_words_after_it_and_shows_the_full_text() {
        let mut book = Book::default();
        let first = live(vec![text("a", "Two of your ")]);
        let version = book.note(Some(&first));
        let mut shown = Vec::new();
        assert_eq!(take(&mut shown, book.since(None, first)).unwrap().len(), 1);

        let second = live(vec![text("a", "Two of your sessions wait. Ναι.")]);
        book.note(Some(&second));
        let part = book.since(Some(version), second);
        assert_eq!(part.items[0].from, Some(12));
        assert_eq!(
            part.items[0].item.body,
            DosiBody::Text {
                text: "sessions wait. Ναι.".to_owned(),
                live: true
            }
        );
        let changed = take(&mut shown, part).unwrap();
        assert_eq!(changed, vec![text("a", "Two of your sessions wait. Ναι.")]);
        assert_eq!(shown, changed);
    }

    #[test]
    fn a_text_that_does_not_continue_the_known_one_goes_whole() {
        let mut book = Book::default();
        let version = book.note(Some(&live(vec![text("a", "Two of your")])));
        let rewritten = live(vec![text("a", "Three of your sessions")]);
        book.note(Some(&rewritten));
        assert_eq!(book.since(Some(version), rewritten).items[0].from, None);
    }

    #[test]
    fn a_part_for_another_text_than_the_shown_one_changes_nothing() {
        let mut shown = vec![text("a", "Two")];
        let mut part = live(vec![text("a", " of your")]);
        part.items[0].from = Some(9);
        assert!(take(&mut shown, part).is_none());
        assert_eq!(shown, vec![text("a", "Two")]);

        let mut stranger = live(vec![text("b", " of your")]);
        stranger.items[0].from = Some(3);
        assert!(take(&mut shown, stranger).is_none());
    }

    #[test]
    fn only_unfinished_items_of_the_turn_are_taken() {
        let mut finished = text("a", "Done.");
        finished.body = DosiBody::Text {
            text: "Done.".to_owned(),
            live: false,
        };
        assert!(take(&mut Vec::new(), live(vec![finished])).is_none());

        let mut other = text("a", "Two");
        other.turn = "another".to_owned();
        assert!(take(&mut Vec::new(), live(vec![other])).is_none());

        let many = (0..=MAX_LIVE_ITEMS)
            .map(|index| text(&index.to_string(), "Two"))
            .collect();
        assert!(take(&mut Vec::new(), live(many)).is_none());
    }
}
