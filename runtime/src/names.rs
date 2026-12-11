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

const ROOT: usize = 0;

#[derive(Clone, Copy)]
enum Target {
    Unique(usize),
    Ambiguous,
}

pub(crate) struct MentionNames {
    nodes: Vec<End>,
}

#[derive(Default)]
struct End {
    next: Vec<([char; 3], usize)>,
    fail: usize,
    shorter: Option<usize>,
    signs: usize,
    name: Option<Target>,
}

impl MentionNames {
    #[cfg(feature = "host")]
    pub(crate) fn new<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        Self::indexed(names.enumerate())
    }

    fn indexed<'a>(names: impl Iterator<Item = (usize, &'a str)>) -> Self {
        let mut nodes = vec![End::default()];
        for (place, name) in names {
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
            if at != ROOT {
                nodes[at].name = Some(match nodes[at].name {
                    None => Target::Unique(place),
                    Some(Target::Unique(known)) if known == place => Target::Unique(place),
                    Some(_) => Target::Ambiguous,
                });
            }
        }
        let mut waiting: VecDeque<usize> = nodes[ROOT].next.iter().map(|(_, next)| *next).collect();
        while let Some(at) = waiting.pop_front() {
            let fail = nodes[at].fail;
            nodes[at].shorter = nodes[fail].name.map(|_| fail).or(nodes[fail].shorter);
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

    pub(crate) fn find(&self, text: &str) -> Vec<(Range<usize>, usize)> {
        let mut found = Vec::new();
        let signs: Vec<char> = text.chars().collect();
        let words: Vec<bool> = signs.iter().copied().map(in_a_word).collect();
        let starts_mention =
            |at: usize| at > 0 && signs[at - 1] == '@' && (at < 2 || !words[at - 2]);
        if !(1..signs.len()).any(starts_mention) {
            return found;
        }
        let bounds: Vec<usize> = text
            .char_indices()
            .map(|(at, _)| at)
            .chain([text.len()])
            .collect();
        let mut node = ROOT;
        for at in (0..signs.len()).rev() {
            node = self.after(node, lower(signs[at]));
            if !starts_mention(at) {
                continue;
            }
            let mut here = self.nodes[node]
                .name
                .map(|_| node)
                .or(self.nodes[node].shorter);
            while let Some(place) = here {
                let end = &self.nodes[place];
                let after = at + end.signs;
                if after == signs.len() || !words[after] {
                    if let Some(Target::Unique(index)) = end.name {
                        found.push((bounds[at - 1]..bounds[after], index));
                    }
                    // An ambiguous full name must not fall back to a shorter session.
                    break;
                }
                here = end.shorter;
            }
        }
        found.reverse();
        found
    }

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

    fn by_rule(text: &str, names: &[&str]) -> Vec<(Range<usize>, usize)> {
        let mut found = Vec::new();
        for (index, _) in text.match_indices('@') {
            if text[..index].chars().next_back().is_some_and(in_a_word) {
                continue;
            }
            let rest = &text[index + 1..];
            let mut best: Option<(usize, Option<usize>)> = None;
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
                let length = rest.len() - after.len();
                match best {
                    Some((longest, _)) if length < longest => {}
                    Some((longest, _)) if length == longest => best = Some((longest, None)),
                    _ => best = Some((length, Some(place))),
                }
            }
            if let Some((length, Some(place))) = best {
                found.push((index..index + 1 + length, place));
            }
        }
        found
    }

    #[test]
    fn a_tied_mention_does_not_route_to_either_session_or_a_shorter_name() {
        for names in [
            ["Fox", "Fox Build", "fox build", "Owl"],
            ["FOX BUILD", "Owl", "Fox", "Fox Build"],
            ["Owl", "Fox Build", "Fox Build", "Fox"],
        ] {
            let text = "@Fox Build, ask @Owl. @fox build and @Fox.";
            let matched = mentions(text, names.iter().copied().enumerate())
                .into_iter()
                .map(|(range, i)| (&text[range], names[i]))
                .collect::<Vec<_>>();
            assert_eq!(matched, [("@Owl", "Owl"), ("@Fox", "Fox")]);
        }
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
                mentions(&text, names.iter().copied().enumerate()),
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
            mentions(&text, names.iter().copied().enumerate());
            assert!(started.elapsed() < Duration::from_secs(1));
        }
    }
}
