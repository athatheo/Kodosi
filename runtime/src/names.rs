use std::collections::HashSet;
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
/// the end of a word, the longest name where several fit, and the first of names that are as long.
/// Each mention is the bytes of its `@` and its name, with the place of the name in `names`, and a
/// name can hold the `@` of another mention. The host delivers a project's message to the sessions
/// that it mentions, and every app draws the mentions that the runtime reads by this rule.
pub(crate) fn mentions(text: &str, names: &[&str]) -> Vec<(Range<usize>, usize)> {
    let mut found = Vec::new();
    if !text.contains('@') {
        return found;
    }
    // The names in lower case sign by sign, in the order of words, so that the names that start as
    // the words after an `@` do stand together, each name before the longer names that it starts.
    let lowered: Vec<Vec<[char; 3]>> = names
        .iter()
        .map(|name| name.chars().map(lower).collect())
        .collect();
    let mut sorted: Vec<usize> = (0..names.len())
        .filter(|place| !lowered[*place].is_empty())
        .collect();
    sorted.sort_by(|a, b| lowered[*a].cmp(&lowered[*b]).then(a.cmp(b)));
    for (index, _) in text.match_indices('@') {
        if text[..index].chars().next_back().is_some_and(in_a_word) {
            continue;
        }
        let rest = &text[index + 1..];
        let mut names_here = &sorted[..];
        let mut best: Option<(usize, usize, usize)> = None;
        for (depth, (at, sign)) in rest.char_indices().enumerate() {
            let sign_lowered = lower(sign);
            let before = |place: &usize| {
                lowered[*place]
                    .get(depth)
                    .is_none_or(|own| *own < sign_lowered)
            };
            let up_to = |place: &usize| {
                lowered[*place]
                    .get(depth)
                    .is_none_or(|own| *own <= sign_lowered)
            };
            names_here =
                &names_here[names_here.partition_point(before)..names_here.partition_point(up_to)];
            if names_here.is_empty() {
                break;
            }
            let end = at + sign.len_utf8();
            if rest[end..].chars().next().is_some_and(in_a_word) {
                continue;
            }
            for &place in names_here
                .iter()
                .take_while(|place| lowered[**place].len() == depth + 1)
            {
                let longer = best.is_none_or(|(bytes, first, _)| {
                    names[place].len() > bytes || (names[place].len() == bytes && place < first)
                });
                if longer {
                    best = Some((names[place].len(), place, end));
                }
            }
        }
        if let Some((_, place, length)) = best {
            found.push((index..index + 1 + length, place));
        }
    }
    found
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
