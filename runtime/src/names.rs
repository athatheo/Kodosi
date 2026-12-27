//! Names that Kodosi makes up, what tells equal names apart, their order, and the names that a text
//! mentions.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    ops::Range,
};

const ADJECTIVES: [&str; 55] = [
    "Amber", "Arctic", "Azure", "Brass", "Bronze", "Cedar", "Cobalt", "Copper", "Coral", "Crimson",
    "Crystal", "Dusk", "Ember", "Fern", "Flint", "Frost", "Golden", "Granite", "Hazel", "Indigo",
    "Iron", "Ivory", "Jade", "Jasper", "Juniper", "Lapis", "Maple", "Marble", "Misty", "Moss",
    "Nimble", "Obsidian", "Onyx", "Opal", "Pearl", "Pine", "Quartz", "Rosewood", "Ruby", "Rustic",
    "Sage", "Sandy", "Scarlet", "Shadow", "Silver", "Slate", "Steel", "Stone", "Swift", "Tawny",
    "Timber", "Topaz", "Verdant", "Violet", "Willow",
];

const ANIMALS: [&str; 49] = [
    "Badger", "Bear", "Bobcat", "Cardinal", "Condor", "Cougar", "Crane", "Crow", "Deer", "Eagle",
    "Elk", "Falcon", "Finch", "Fox", "Gecko", "Goose", "Hawk", "Heron", "Ibis", "Jaguar", "Jay",
    "Kestrel", "Lark", "Leopard", "Lynx", "Marten", "Merlin", "Moose", "Newt", "Orca", "Osprey",
    "Otter", "Owl", "Panther", "Pelican", "Puma", "Quail", "Raccoon", "Raven", "Robin", "Salmon",
    "Seal", "Sparrow", "Stork", "Swan", "Tiger", "Viper", "Wolf", "Wren",
];

pub(crate) fn new_session(taken: &HashSet<&str>) -> String {
    pair(taken, |adjective, animal| format!("{adjective} {animal}"))
}

pub(crate) fn new_branch(taken: &HashSet<&str>) -> String {
    pair(taken, |adjective, animal| {
        format!("{}-{}", adjective.to_lowercase(), animal.to_lowercase())
    })
}

/// How a person sorts names: capital letters do not count, and "Studio 2" stands before "Studio 10".
pub(crate) fn in_order(left: &str, right: &str) -> Ordering {
    let (left, right) = (left.to_lowercase(), right.to_lowercase());
    let (mut one, mut other) = (left.as_str(), right.as_str());
    while let (Some(first), Some(second)) = (one.chars().next(), other.chars().next()) {
        let order = if first.is_ascii_digit() && second.is_ascii_digit() {
            let (digits, rest) = number(one);
            let (against, after) = number(other);
            (one, other) = (rest, after);
            digits.len().cmp(&against.len()).then(digits.cmp(against))
        } else {
            (one, other) = (&one[first.len_utf8()..], &other[second.len_utf8()..]);
            first.cmp(&second)
        };
        if order.is_ne() {
            return order;
        }
    }
    one.len().cmp(&other.len())
}

/// Gives each thing a name of its own. The end of its id follows a name that several have.
pub(crate) fn tell_apart<'a>(things: impl IntoIterator<Item = (&'a str, &'a mut String)>) {
    const SHORT: usize = 8;
    let mut named = HashMap::<String, Vec<(&str, &mut String)>>::new();
    for (id, name) in things {
        let same = named.entry(name.trim().to_lowercase()).or_default();
        same.push((id, name));
    }
    for same in named.into_values().filter(|same| same.len() > 1) {
        let end = |id: &'a str, length: usize| {
            let start = id.len().saturating_sub(length);
            id.get(start..).unwrap_or(id)
        };
        let differ = |length: &usize| {
            let ends = same.iter().map(|(id, _)| end(id, *length));
            ends.collect::<HashSet<_>>().len() == same.len()
        };
        let longest = same
            .iter()
            .map(|(id, _)| id.len())
            .max()
            .unwrap_or_default();
        let length = (SHORT..longest).find(differ).unwrap_or(longest);
        for (id, name) in same {
            *name = format!("{} · {}", name.trim(), end(id, length));
        }
    }
}

/// The digits that a text starts with, without zeros in front, and what follows them.
fn number(text: &str) -> (&str, &str) {
    let end = text.find(|letter: char| !letter.is_ascii_digit());
    let (digits, rest) = text.split_at(end.unwrap_or(text.len()));
    (digits.trim_start_matches('0'), rest)
}

pub(crate) fn unused(name: String, taken: &HashSet<&str>) -> String {
    if !taken.contains(name.as_str()) {
        return name;
    }
    (2..=taken.len() + 1)
        .map(|number| format!("{name} {number}"))
        .find(|candidate| !taken.contains(candidate.as_str()))
        .unwrap_or(name)
}

#[cfg(feature = "host")]
pub(crate) fn is_generated(name: &str) -> bool {
    let known = |adjective: &str, animal: &str| {
        ADJECTIVES.contains(&adjective) && ANIMALS.contains(&animal)
    };
    let lowercase =
        |words: &[&str], word: &str| words.iter().any(|known| known.to_lowercase() == word);
    match name.split(' ').collect::<Vec<_>>()[..] {
        [adjective, animal] => known(adjective, animal),
        [adjective, animal, number] => {
            known(adjective, animal) && number.parse::<u32>().is_ok_and(|number| number >= 2)
        }
        [branch] => branch.split_once('-').is_some_and(|(adjective, animal)| {
            lowercase(&ADJECTIVES, adjective) && lowercase(&ANIMALS, animal)
        }),
        _ => false,
    }
}

fn pair(taken: &HashSet<&str>, form: impl Fn(&str, &str) -> String) -> String {
    let pairs = ADJECTIVES.len() * ANIMALS.len();
    let named = |index: usize| {
        form(
            ADJECTIVES[index / ANIMALS.len()],
            ANIMALS[index % ANIMALS.len()],
        )
    };
    let first = random_below(pairs);
    (first..first + pairs)
        .map(|index| named(index % pairs))
        .find(|name| !taken.contains(name.as_str()))
        .unwrap_or_else(|| unused(named(first), taken))
}

fn random_below(count: usize) -> usize {
    let mut random = [0; size_of::<usize>()];
    if aws_lc_rs::rand::fill(&mut random).is_err() {
        return 0;
    }
    usize::from_le_bytes(random) % count
}

pub(crate) fn mentions<'a>(
    text: &str,
    names: impl Iterator<Item = (usize, &'a str)>,
) -> Vec<(Range<usize>, usize)> {
    if !text.contains('@') {
        return Vec::new();
    }
    MentionNames::indexed(names).find(text)
}

/// The names that a text can mention, as a tree of their letters. The first node is its root.
pub(crate) struct MentionNames(Vec<Node>);

#[derive(Default)]
struct Node {
    next: HashMap<[char; 3], usize>,
    /// The place of the name that ends here, or no place when several names are the same.
    name: Option<Option<usize>>,
}

impl MentionNames {
    #[cfg(feature = "host")]
    pub(crate) fn new<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        Self::indexed(names.enumerate())
    }

    fn indexed<'a>(names: impl Iterator<Item = (usize, &'a str)>) -> Self {
        let mut nodes = vec![Node::default()];
        for (place, name) in names {
            let mut at = 0;
            for letter in name.chars() {
                let added = nodes.len();
                at = *nodes[at].next.entry(lower(letter)).or_insert(added);
                if at == added {
                    nodes.push(Node::default());
                }
            }
            let known = nodes[at].name.replace(Some(place));
            if known.is_some_and(|known| known != Some(place)) {
                nodes[at].name = Some(None);
            }
        }
        Self(nodes)
    }

    pub(crate) fn find(&self, text: &str) -> Vec<(Range<usize>, usize)> {
        let mut found = Vec::new();
        let mut after_word = false;
        for (at, letter) in text.char_indices() {
            if letter == '@'
                && !after_word
                && let Some((length, Some(place))) = self.longest(&text[at + 1..])
            {
                found.push((at..at + 1 + length, place));
            }
            after_word = in_a_word(letter);
        }
        found
    }

    /// The longest name that these words start with and that ends where one of them ends.
    fn longest(&self, words: &str) -> Option<(usize, Option<usize>)> {
        let mut found = None;
        let mut node = &self.0[0];
        let mut letters = words.char_indices().peekable();
        while let Some((_, letter)) = letters.next()
            && let Some(next) = node.next.get(&lower(letter))
        {
            node = &self.0[*next];
            let after = letters.peek();
            if let Some(name) = node.name
                && after.is_none_or(|(_, letter)| !in_a_word(*letter))
            {
                found = Some((after.map_or(words.len(), |(at, _)| *at), name));
            }
        }
        found
    }
}

fn lower(sign: char) -> [char; 3] {
    let mut lower = ['\0'; 3];
    for (slot, sign) in lower.iter_mut().zip(sign.to_lowercase()) {
        *slot = sign;
    }
    lower
}

fn in_a_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    /// People approve devices by name. A new name must not impersonate a trusted device.
    #[test]
    fn a_device_that_asks_for_approval_cannot_look_like_a_trusted_one() {
        let ids = ["local", "device-a12345678", "device-b12345678"];
        let mut trusted = ["Studio", "Studio", "studio "].map(str::to_owned);
        let mut asking = ["Studio", "Phone"].map(str::to_owned);
        let requests = ["request-a12345678", "request-c12345678"];
        tell_apart(
            ids.into_iter()
                .zip(&mut trusted)
                .chain(requests.into_iter().zip(&mut asking)),
        );
        let names = trusted.iter().chain(&asking).collect::<HashSet<_>>();
        assert_eq!(names.len(), 5, "{names:?}");
        assert!(trusted.iter().all(|name| name.contains('·')));
        assert_eq!(asking[1], "Phone");
    }

    #[test]
    fn a_tied_mention_does_not_route_to_either_session_or_a_shorter_name() {
        for names in [
            ["Fox", "Fox Build", "fox build", "Owl"],
            ["FOX BUILD", "Owl", "Fox", "Fox Build"],
            ["Owl", "Fox Build", "Fox Build", "Fox"],
        ] {
            let text = "@Fox Build, ask @Owl. @fox build and @Fox. a@Fox @Foxes";
            let matched = mentions(text, names.iter().copied().enumerate())
                .into_iter()
                .map(|(range, i)| (&text[range], names[i]))
                .collect::<Vec<_>>();
            assert_eq!(matched, [("@Owl", "Owl"), ("@Fox", "Fox")]);
        }
    }
}
