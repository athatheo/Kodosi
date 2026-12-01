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

/// The sessions that `text` mentions, by the rule of `mentions`.
#[cfg(feature = "host")]
pub(crate) fn named<T: Copy>(text: &str, sessions: &[(T, &str)]) -> Vec<T> {
    let names: Vec<&str> = sessions.iter().map(|(_, name)| *name).collect();
    mentions(text, &names)
        .into_iter()
        .map(|(_, place)| sessions[place].0)
        .collect()
}

/// Where `text` mentions one of `names`: an `@` that starts a word, then the name in any case up to
/// the end of a word, the longest name where several fit. Each mention is the bytes of its `@` and
/// its name, with the place of the name in `names`. The host delivers a project's message to the
/// sessions that it mentions, and every app draws the mentions that the runtime reads by this rule.
pub(crate) fn mentions(text: &str, names: &[&str]) -> Vec<(Range<usize>, usize)> {
    let mut found: Vec<(Range<usize>, usize)> = Vec::new();
    for (index, _) in text.match_indices('@') {
        let inside = found.last().is_some_and(|(last, _)| index < last.end);
        if inside || text[..index].chars().next_back().is_some_and(in_a_word) {
            continue;
        }
        let rest = &text[index + 1..];
        let best = names
            .iter()
            .enumerate()
            .filter(|(_, name)| !name.is_empty())
            .filter_map(|(place, name)| {
                let after = after_name(rest, name)?;
                let ends = !after.chars().next().is_some_and(in_a_word);
                ends.then_some((place, name.len(), rest.len() - after.len()))
            })
            .max_by_key(|(_, length, _)| *length);
        if let Some((place, _, length)) = best {
            found.push((index..index + 1 + length, place));
        }
    }
    found
}

fn in_a_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn after_name<'text>(text: &'text str, name: &str) -> Option<&'text str> {
    let mut rest = text.chars();
    for expected in name.chars() {
        if !rest.next()?.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
    }
    Some(rest.as_str())
}
