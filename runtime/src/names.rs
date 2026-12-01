use std::collections::{HashSet, VecDeque};
use std::ops::Range;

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

/// Branch sessions reuse the branch name, so callers pass existing session names in `taken`.
pub(crate) fn new_branch(taken: &HashSet<&str>) -> String {
    pair(taken, |adjective, animal| {
        format!("{}-{}", adjective.to_lowercase(), animal.to_lowercase())
    })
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

/// The name is one that Kodosi made up for a session or a branch, not one that a person chose.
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

/// The sessions that `text` mentions, by the rule of `mentions`. Of two sessions whose names are as
/// long, the host has always given the mention to the later one, so it reads them from the last.
#[cfg(feature = "host")]
pub(crate) fn named<T: Copy>(text: &str, sessions: &[(T, &str)]) -> Vec<T> {
    let names: Vec<&str> = sessions.iter().rev().map(|(_, name)| *name).collect();
    mentions(text, &names)
        .into_iter()
        .map(|(_, place)| sessions[sessions.len() - 1 - place].0)
        .collect()
}

/// Where `text` mentions one of `names`: each `@` that starts a word, then the name in any case up to
/// the end of a word, the longest name in bytes where several fit, and the first of names that are as
/// long. Each mention is the bytes of its `@` and its name, with the place of the name in `names`,
/// and a name can hold the `@` of another mention. The host delivers a project's message to the
/// sessions that it mentions, and every app draws the mentions that the runtime reads by this rule.
pub(crate) fn mentions(text: &str, names: &[&str]) -> Vec<(Range<usize>, usize)> {
    let mut found = Vec::new();
    if !text.contains('@') {
        return found;
    }
    let signs: Vec<char> = text.chars().collect();
    let words: Vec<bool> = signs.iter().copied().map(in_a_word).collect();
    let starts_mention = |at: usize| at > 0 && signs[at - 1] == '@' && (at < 2 || !words[at - 2]);
    if !(1..signs.len()).any(starts_mention) {
        return found;
    }
    let bounds: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect();
    let ends = Ends::of(names);
    let mut node = ROOT;
    for at in (0..signs.len()).rev() {
        node = ends.after(node, lower(signs[at]));
        if !starts_mention(at) {
            continue;
        }
        // The names that the words start with here, from the longest, while one further on could
        // still beat the best of them that ends at the end of a word.
        let mut best: Option<(Named, usize)> = None;
        let mut here = ends.nodes[node]
            .name
            .map(|_| node)
            .or(ends.nodes[node].shorter);
        while let Some(place) = here {
            let end = &ends.nodes[place];
            let after = at + end.signs;
            if after == signs.len() || !words[after] {
                let fitting = end.name.unwrap_or_default();
                if best.is_none_or(|(kept, _)| fitting.beats(kept)) {
                    best = Some((fitting, end.signs));
                }
            }
            here = end.shorter.filter(|shorter| {
                let further = ends.nodes[*shorter].best.unwrap_or_default();
                best.is_none_or(|(kept, _)| further.beats(kept))
            });
        }
        if let Some((fitting, length)) = best {
            found.push((bounds[at - 1]..bounds[at + length], fitting.place));
        }
    }
    found.reverse();
    found
}

const ROOT: usize = 0;

/// A name that the words can mention: its length in bytes and its place among the names.
#[derive(Clone, Copy, Default)]
struct Named {
    bytes: usize,
    place: usize,
}

impl Named {
    fn beats(self, other: Self) -> bool {
        self.bytes > other.bytes || (self.bytes == other.bytes && self.place < other.place)
    }
}

/// The names in lower case from their last sign, with the links of Aho and Corasick, so that one
/// pass over the words from their end finds at each sign every name that the words start with
/// there. Each sign of the words is read once, however many names fit at once.
struct Ends {
    nodes: Vec<End>,
}

#[derive(Default)]
struct End {
    /// The signs before these, in order, with their nodes.
    next: Vec<([char; 3], usize)>,
    /// The node of the longest start of these signs, shorter than them, that the tree also holds.
    fail: usize,
    /// The next node, on the way of `fail`, at which a name starts.
    shorter: Option<usize>,
    /// The number of signs from the root.
    signs: usize,
    /// The name of these signs: of the names that are the same in lower case, the one that beats
    /// the others.
    name: Option<Named>,
    /// The name, here or on the way of `shorter`, that the others there do not beat.
    best: Option<Named>,
}

impl Ends {
    fn of(names: &[&str]) -> Self {
        let mut nodes = vec![End::default()];
        for (place, name) in names.iter().enumerate() {
            let mut at = ROOT;
            for sign in name.chars().rev() {
                let sign = lower(sign);
                at = match nodes[at]
                    .next
                    .binary_search_by_key(&sign, |(next, _)| *next)
                {
                    Ok(found) => nodes[at].next[found].1,
                    Err(slot) => {
                        let added = nodes.len();
                        let signs = nodes[at].signs + 1;
                        nodes.push(End {
                            signs,
                            ..End::default()
                        });
                        nodes[at].next.insert(slot, (sign, added));
                        added
                    }
                };
            }
            let listed = Named {
                bytes: name.len(),
                place,
            };
            if at != ROOT && nodes[at].name.is_none_or(|kept| listed.beats(kept)) {
                nodes[at].name = Some(listed);
            }
        }
        let mut waiting: VecDeque<usize> = nodes[ROOT].next.iter().map(|(_, next)| *next).collect();
        while let Some(at) = waiting.pop_front() {
            let fail = nodes[at].fail;
            let shorter = nodes[fail].name.map(|_| fail).or(nodes[fail].shorter);
            let further = shorter.and_then(|shorter| nodes[shorter].best);
            nodes[at].shorter = shorter;
            nodes[at].best = match (nodes[at].name, further) {
                (Some(name), Some(further)) if further.beats(name) => Some(further),
                (name, further) => name.or(further),
            };
            for index in 0..nodes[at].next.len() {
                let (sign, next) = nodes[at].next[index];
                let mut back = fail;
                nodes[next].fail = loop {
                    if let Some(found) = step(&nodes, back, sign) {
                        break found;
                    }
                    if back == ROOT {
                        break ROOT;
                    }
                    back = nodes[back].fail;
                };
                waiting.push_back(next);
            }
        }
        Self { nodes }
    }

    /// The node of the longest start of `sign` and then the signs of `at` that the tree holds.
    fn after(&self, mut at: usize, sign: [char; 3]) -> usize {
        loop {
            if let Some(next) = step(&self.nodes, at, sign) {
                return next;
            }
            if at == ROOT {
                return ROOT;
            }
            at = self.nodes[at].fail;
        }
    }
}

fn step(nodes: &[End], at: usize, sign: [char; 3]) -> Option<usize> {
    let next = &nodes[at].next;
    next.binary_search_by_key(&sign, |(next, _)| *next)
        .ok()
        .map(|found| next[found].1)
}

/// A sign in lower case, which is at most three signs.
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
    use std::time::{Duration, Instant};

    /// The rule of `mentions` as it reads: each name tried after each `@` that starts a word.
    fn by_rule(text: &str, names: &[&str]) -> Vec<(Range<usize>, usize)> {
        let mut found = Vec::new();
        for (index, _) in text.match_indices('@') {
            if text[..index].chars().next_back().is_some_and(in_a_word) {
                continue;
            }
            let rest = &text[index + 1..];
            let mut best: Option<(usize, usize, usize)> = None;
            for (place, name) in names.iter().enumerate() {
                let mut signs = rest.chars();
                let fits = !name.is_empty()
                    && name.chars().all(|sign| {
                        signs
                            .next()
                            .is_some_and(|written| lower(written) == lower(sign))
                    });
                let after = signs.as_str();
                if !fits || after.chars().next().is_some_and(in_a_word) {
                    continue;
                }
                if best.is_none_or(|(bytes, first, _)| {
                    name.len() > bytes || (name.len() == bytes && place < first)
                }) {
                    best = Some((name.len(), place, rest.len() - after.len()));
                }
            }
            if let Some((_, place, length)) = best {
                found.push((index..index + 1 + length, place));
            }
        }
        found
    }

    #[test]
    fn a_mention_goes_to_the_name_that_the_rule_gives() {
        let signs = [
            "@", "@", " ", "a", "A", "b", "_", ".", "é", "É", "k", "K", "\u{212a}", "ß", "ẞ", "1",
            "\n", "a @", "@a",
        ];
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % most.max(1) as u64).unwrap_or_default()
        };
        for _ in 0..20_000 {
            let text: Vec<&str> = (0..next(16)).map(|_| signs[next(signs.len())]).collect();
            // Names from the words, in any case, mention them, also several at once.
            let names: Vec<String> = (0..next(8))
                .map(|_| {
                    let from = next(text.len() + 1);
                    let name = text[from..from + next(text.len() + 1 - from)].concat();
                    match next(3) {
                        0 => name.to_uppercase(),
                        1 => name.to_lowercase(),
                        _ => name,
                    }
                })
                .collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let text = text.concat();
            assert_eq!(
                mentions(&text, &names),
                by_rule(&text, &names),
                "{text:?} {names:?}"
            );
        }
    }

    #[test]
    fn mentions_read_each_sign_once_however_long_the_names() {
        let names: Vec<String> = (0..100)
            .map(|place| format!("{}{place}", "@".repeat(125)))
            .chain((0..100).map(|place| format!("{}{place}", "a ".repeat(62))))
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for text in [
            "@".repeat(64 * 1024),
            format!("@{} ", "a ".repeat(62)).repeat(520),
            "@a ".repeat(21_000),
        ] {
            let started = Instant::now();
            mentions(&text, &names);
            assert!(started.elapsed() < Duration::from_secs(1));
        }
    }
}
