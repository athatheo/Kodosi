use std::ops::Range;

const WORDS_THAT_STOP: usize = 2;
const WORDS_OF_AN_ECHO: usize = 4;
const LONGEST_ACKNOWLEDGEMENT: usize = 4;

const ACKNOWLEDGEMENTS: &[&[&str]] = &[
    &["uh", "huh"],
    &["i", "see"],
    &["got", "it"],
    &["all", "right"],
    &["thank", "you"],
    &["makes", "sense"],
    &["of", "course"],
    &["go", "on"],
    &["yeah"],
    &["yes"],
    &["yep"],
    &["yup"],
    &["ok"],
    &["okay"],
    &["right"],
    &["sure"],
    &["uhhuh"],
    &["uh"],
    &["um"],
    &["oh"],
    &["ah"],
    &["cool"],
    &["nice"],
    &["great"],
    &["good"],
    &["true"],
    &["exactly"],
    &["alright"],
    &["thanks"],
];

const OPENERS: &[&str] = &[
    "wait", "no", "nope", "but", "actually", "hold", "hang", "sorry", "excuse", "hey", "listen",
    "stop", "dosi",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    End,
    Stop,
    Wait,
    Repeat,
}

const ENDS: &[&[&str]] = &[
    &["goodbye"],
    &["good", "bye"],
    &["bye"],
    &["bye", "bye"],
    &["bye", "for", "now"],
    &["thats", "all"],
    &["that", "is", "all"],
    &["thats", "all", "for", "now"],
    &["that", "is", "all", "for", "now"],
    &["end", "the", "talk"],
    &["stop", "the", "talk"],
    &["stop", "listening"],
    &["talk", "to", "you", "later"],
];

const STOPS: &[&[&str]] = &[
    &["stop"],
    &["stop", "it"],
    &["stop", "that"],
    &["stop", "talking"],
    &["quiet"],
    &["be", "quiet"],
    &["shh"],
    &["shush"],
    &["enough"],
    &["thats", "enough"],
    &["never", "mind"],
    &["nevermind"],
    &["cancel"],
    &["cancel", "that"],
    &["forget", "it"],
];

const WAITS: &[&[&str]] = &[
    &["wait"],
    &["wait", "a", "moment"],
    &["wait", "a", "second"],
    &["hold", "on"],
    &["hang", "on"],
    &["one", "moment"],
    &["one", "second"],
    &["just", "a", "moment"],
    &["just", "a", "second"],
    &["pause"],
];

const REPEATS: &[&[&str]] = &[
    &["repeat"],
    &["repeat", "that"],
    &["say", "that", "again"],
    &["say", "it", "again"],
    &["again"],
    &["once", "more"],
    &["one", "more", "time"],
    &["can", "you", "repeat", "that"],
    &["could", "you", "repeat", "that"],
    &["can", "you", "say", "that", "again"],
    &["could", "you", "say", "that", "again"],
    &["what"],
    &["what", "did", "you", "say"],
    &["what", "was", "that"],
    &["pardon"],
    &["come", "again"],
    &["i", "didnt", "catch", "that"],
    &["i", "did", "not", "catch", "that"],
];

const POLITE: &[&str] = &["dosi", "please", "okay", "ok", "hey", "thanks", "now"];

pub(super) fn command(heard: &str) -> Option<Command> {
    command_in(bare(&words(heard)))
}

pub(super) fn multilingual_command(heard: &str) -> Option<Command> {
    let trimmed = heard
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    match trimmed.as_str() {
        "σταμάτα" | "σταμάτησε" | "σταμάτα να μιλάς" | "停" | "停止" | "别说了" => {
            Some(Command::Stop)
        }
        "περίμενε" | "μισό λεπτό" | "等一下" | "稍等" => Some(Command::Wait),
        "επανάλαβε" | "πες το ξανά" | "πες το πάλι" | "再说一遍" | "重复一遍" => {
            Some(Command::Repeat)
        }
        "αντίο" | "γεια χαρά" | "τέλος συζήτησης" | "再见" | "结束对话" => {
            Some(Command::End)
        }
        _ => None,
    }
}

fn command_in(said: &[String]) -> Option<Command> {
    let is = |phrases: &[&[&str]]| phrases.iter().any(|phrase| same(said, phrase));
    if is(ENDS) {
        Some(Command::End)
    } else if is(STOPS) {
        Some(Command::Stop)
    } else if is(WAITS) {
        Some(Command::Wait)
    } else if is(REPEATS) {
        Some(Command::Repeat)
    } else {
        None
    }
}

fn bare(words: &[String]) -> &[String] {
    let polite = |word: &String| POLITE.contains(&word.as_str());
    let from = words.iter().take_while(|word| polite(word)).count();
    let to = words.len()
        - words[from..]
            .iter()
            .rev()
            .take_while(|word| polite(word))
            .count();
    &words[from..to]
}

fn same(said: &[String], phrase: &[&str]) -> bool {
    said.len() == phrase.len() && said.iter().zip(phrase).all(|(word, known)| word == known)
}

fn begins_command(words: &[String]) -> bool {
    let said = bare(words);
    !said.is_empty()
        && REPEATS.iter().chain(ENDS).any(|phrase| {
            said.len() <= phrase.len()
                && said.iter().zip(*phrase).all(|(word, known)| word == known)
        })
}

const NOT_AN_END: &[&str] = &[
    "and", "but", "or", "because", "although", "unless", "until", "whereas", "nor", "the", "a",
    "an", "my", "your", "its", "our", "their", "um", "uh", "er",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    Command,
    Question,
    Unfinished,
    Undecided,
}

pub(super) fn ending(heard: &str) -> Ending {
    let text = heard.trim_end();
    let all = words(text);
    let said = bare(&all);
    if command_in(said).is_some() && !same(said, &["what"]) {
        Ending::Command
    } else if text.ends_with([',', ':', '-', '\u{2013}', '\u{2014}', '\u{2026}'])
        || text.ends_with("...")
        || (all.len() > 1
            && all
                .last()
                .is_some_and(|last| NOT_AN_END.contains(&last.as_str())))
    {
        Ending::Unfinished
    } else if all.len() > 1 && text.ends_with(['?', '？']) {
        Ending::Question
    } else {
        Ending::Undecided
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Interrupt,
    Acknowledgement,
    Echo,
    Unclear,
}

pub(super) fn judge(heard: &str, said: &str) -> Verdict {
    let all = words(heard);
    if all.is_empty() {
        return Verdict::Unclear;
    }
    if is_acknowledgement(&all) {
        return Verdict::Acknowledgement;
    }
    let runs = theirs(&all, said);
    let Some(first) = runs.first() else {
        return Verdict::Echo;
    };
    let own = &all[first.start..];
    if is_acknowledgement(own) {
        return Verdict::Acknowledgement;
    }
    let opens = runs
        .iter()
        .any(|run| OPENERS.contains(&all[run.start].as_str()));
    if opens {
        return Verdict::Interrupt;
    }
    if begins_command(own) {
        return Verdict::Unclear;
    }
    if own.len() >= WORDS_THAT_STOP {
        return Verdict::Interrupt;
    }
    Verdict::Unclear
}

pub(super) fn own<'heard>(heard: &'heard str, said: &str) -> &'heard str {
    let all = words_at(heard);
    let names: Vec<String> = all.iter().map(|(_, word)| word.clone()).collect();
    theirs(&names, said)
        .first()
        .map_or("", |run| &heard[all[run.start].0..])
}

fn theirs(all: &[String], said: &str) -> Vec<Range<usize>> {
    let said: Vec<Vec<String>> = said.lines().map(words).collect();
    let dosis: Vec<bool> = all
        .iter()
        .map(|word| said.iter().any(|sentence| sentence.contains(word)))
        .collect();
    let echo = dosis.iter().filter(|dosis| **dosis).count();
    if echo == all.len() {
        return Vec::new();
    }
    if echo < WORDS_OF_AN_ECHO {
        return std::iter::once(0..all.len()).collect();
    }
    let goes_on = |word: &String| {
        said.iter().any(|sentence| {
            sentence
                .iter()
                .rposition(|known| known == word)
                .is_some_and(|at| at + 1 < sentence.len())
        })
    };
    let mut runs = Vec::new();
    let mut at = 0;
    while at < all.len() {
        let start = at;
        while at < all.len() && !dosis[at] {
            at += 1;
        }
        let one = at - start == 1 && start > 0;
        let wrong = one
            && command(&all[start]).is_none()
            && !OPENERS.contains(&all[start].as_str())
            && (at < all.len() || goes_on(&all[start - 1]));
        if at > start && !wrong {
            runs.push(start..at);
        }
        at += 1;
    }
    runs
}

pub(super) fn after_words(text: &str, count: usize) -> &str {
    words_at(text).get(count).map_or("", |(at, _)| &text[*at..])
}

pub(super) fn words(text: &str) -> Vec<String> {
    words_at(text).into_iter().map(|(_, word)| word).collect()
}

fn words_at(text: &str) -> Vec<(usize, String)> {
    let mut words: Vec<(usize, String)> = Vec::new();
    let mut inside = false;
    for (at, sign) in text.char_indices() {
        if sign.is_whitespace() || matches!(sign, '-' | '\u{2013}' | '\u{2014}') {
            inside = false;
        } else if sign.is_alphanumeric() {
            if !inside {
                words.push((at, String::new()));
                inside = true;
            }
            if let Some((_, word)) = words.last_mut() {
                word.extend(sign.to_lowercase());
            }
        }
    }
    words
}

fn is_acknowledgement(words: &[String]) -> bool {
    if words.len() > LONGEST_ACKNOWLEDGEMENT {
        return false;
    }
    let mut rest = words;
    while !rest.is_empty() {
        if is_hum(&rest[0]) {
            rest = &rest[1..];
            continue;
        }
        let Some(phrase) = ACKNOWLEDGEMENTS
            .iter()
            .filter(|phrase| {
                rest.len() >= phrase.len()
                    && rest
                        .iter()
                        .zip(phrase.iter())
                        .all(|(word, known)| word == known)
            })
            .max_by_key(|phrase| phrase.len())
        else {
            return false;
        };
        rest = &rest[phrase.len()..];
    }
    true
}

fn is_hum(word: &str) -> bool {
    let only = |letters: &str| word.chars().all(|sign| letters.contains(sign));
    only("mh") || (word.starts_with("mm") && only("mha"))
}
