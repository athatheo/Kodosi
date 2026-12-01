use std::collections::HashSet;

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

pub(crate) fn new_terminal(taken: &HashSet<&str>) -> String {
    pair(taken, |adjective, animal| format!("{adjective} {animal}"))
}

/// Branch terminals reuse the branch name, so callers pass existing terminal names in `taken`.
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

/// The name is one that Kodosi made up for a terminal or a branch, not one that a person chose.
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

/// Matches case-insensitive `@name` mentions on word boundaries to stay in sync with client
/// highlight parsing.
#[cfg(feature = "host")]
pub(crate) fn named<T: Copy>(text: &str, terminals: &[(T, &str)]) -> Vec<T> {
    let mut found = Vec::new();
    for (index, _) in text.match_indices('@') {
        if text[..index].chars().next_back().is_some_and(in_a_word) {
            continue;
        }
        let rest = &text[index + 1..];
        let best = terminals
            .iter()
            .filter(|(_, name)| {
                !name.is_empty()
                    && after_name(rest, name)
                        .is_some_and(|after| !after.chars().next().is_some_and(in_a_word))
            })
            .max_by_key(|(_, name)| name.len());
        if let Some((terminal, _)) = best {
            found.push(*terminal);
        }
    }
    found
}

#[cfg(feature = "host")]
fn in_a_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

#[cfg(feature = "host")]
fn after_name<'text>(text: &'text str, name: &str) -> Option<&'text str> {
    let mut rest = text.chars();
    for expected in name.chars() {
        if !rest.next()?.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
    }
    Some(rest.as_str())
}
