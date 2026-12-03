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
    let words = words(heard);
    let said = bare(&words);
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

pub(super) fn told(heard: &str) -> bool {
    command(heard).is_some() && !same(bare(&words(heard)), &["what"])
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

/// A thought does not end with one of these words. In 240 recorded thoughts, they end 55 of the 119
/// unfinished ones and none of the finished ones.
const NOT_AN_END: &[&str] = &[
    "and", "but", "or", "because", "although", "unless", "until", "whereas", "nor", "the", "a",
    "an", "my", "your", "its", "our", "their", "um", "uh", "er",
];

/// Whether the words, as a recognizer writes them, stop in the middle of a thought.
pub(super) fn unfinished(heard: &str) -> bool {
    let text = heard.trim_end();
    if text.ends_with([',', ':', '-', '\u{2013}', '\u{2014}', '\u{2026}']) || text.ends_with("...")
    {
        return true;
    }
    let all = words(text);
    all.len() > 1
        && all
            .last()
            .is_some_and(|last| NOT_AN_END.contains(&last.as_str()))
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

/// A recognizer writes a word of Dosi's voice wrong at times, through the echo cancelling.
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

/// Recognizers write a hum in many ways: "mm", "mhm", "hmm", "mm-hmm", and Google's also "mma-m".
fn is_hum(word: &str) -> bool {
    let only = |letters: &str| word.chars().all(|sign| letters.contains(sign));
    only("mh") || (word.starts_with("mm") && only("mha"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_stop_in_the_middle_of_a_thought_are_not_its_end() {
        for text in [
            "Okay, yeah, but.",
            "so while I'm going here,",
            "Could you explain how memories were stored and?",
            "Trying to figure out the best way to organize my",
            "It makes a sound in the right earbud, which is very...",
            "Check the build and then um",
        ] {
            assert!(unfinished(text), "{text}");
        }
        for text in [
            "Which sessions wait for me?",
            "Close the session api.",
            "No.",
            "And",
            "I think so.",
            "What are you working on?",
            "Read it to me as well.",
        ] {
            assert!(!unfinished(text), "{text}");
        }
    }

    #[test]
    fn the_person_tells_the_talk_itself_to_end_stop_wait_or_repeat() {
        for (heard, told) in [
            ("Goodbye.", Command::End),
            ("Okay, that's all, thanks.", Command::End),
            ("Stop.", Command::Stop),
            ("Never mind.", Command::Stop),
            ("Hold on.", Command::Wait),
            ("Say that again, please.", Command::Repeat),
            ("What?", Command::Repeat),
        ] {
            assert_eq!(command(heard), Some(told), "{heard}");
        }
        for heard in [
            "Stop the api session.",
            "That's all I know about it.",
            "What is waiting?",
            "Okay.",
            "",
        ] {
            assert_eq!(command(heard), None, "{heard}");
            assert!(!told(heard), "{heard}");
        }
        assert!(told("Goodbye.") && told("Stop.") && told("Say that again."));
        assert!(!told("What?"), "the start of most questions");
    }

    #[test]
    fn words_that_can_become_a_command_do_not_cut_dosis_answer_before_they_are_whole() {
        assert_eq!(judge("say that", "Two sessions wait."), Verdict::Unclear);
        assert_eq!(judge("that's all", "Two sessions wait."), Verdict::Unclear);
        assert_eq!(judge("say hello", "Two sessions wait."), Verdict::Interrupt);
        assert_eq!(
            judge("stop listening", "Two sessions wait."),
            Verdict::Interrupt
        );
    }

    const SAYING: &str = "Two of your sessions need you.";

    #[test]
    fn acknowledgements_let_dosi_go_on() {
        for words in [
            "mm-hm",
            "Mma-m.",
            "Mhm",
            "Hmm, okay",
            "Yeah.",
            "okay okay",
            "I see",
            "Got it, thanks",
        ] {
            assert_eq!(judge(words, SAYING), Verdict::Acknowledgement, "{words}");
        }
        for words in ["Ham", "Him", "Mama mia"] {
            assert_ne!(judge(words, SAYING), Verdict::Acknowledgement, "{words}");
        }
    }

    #[test]
    fn an_opener_or_two_words_stop_dosi() {
        for words in [
            "wait",
            "Stop!",
            "Dosi",
            "what about the tests",
            "Yes, but the build",
        ] {
            assert_eq!(judge(words, SAYING), Verdict::Interrupt, "{words}");
        }
    }

    #[test]
    fn one_unknown_word_waits_for_more() {
        assert_eq!(judge("tests", SAYING), Verdict::Unclear);
        assert_eq!(judge("", SAYING), Verdict::Unclear);
    }

    #[test]
    fn dosi_hearing_itself_is_an_echo() {
        assert_eq!(judge("sessions need", SAYING), Verdict::Echo);
        assert_eq!(judge("no sessions need", SAYING), Verdict::Interrupt);
        assert_eq!(
            judge("Two of your sessions feed you", SAYING),
            Verdict::Echo,
            "the recognizer wrote one word of Dosi's voice wrong"
        );
        assert_eq!(
            judge("Which of your sessions need you", SAYING),
            Verdict::Interrupt,
            "the person's own word comes first"
        );
        assert_eq!(
            judge("Two of your sessions stop", SAYING),
            Verdict::Interrupt,
            "the person's own word comes last"
        );
        assert_eq!(
            judge("But the second", "But the second one is done."),
            Verdict::Echo,
            "Dosi's own opener"
        );
    }

    #[test]
    fn the_persons_own_words_start_after_the_words_of_dosis_voice() {
        const SAID: &str = "Here is the whole story.\nThe api session started this morning.";
        assert_eq!(
            own("Here is the whole story. The API session stuff", SAID),
            ""
        );
        assert_eq!(
            own("Here is the poll story. Tell me the long story.", SAID),
            "Tell me the long story."
        );
        assert_eq!(
            own("The API session started Wait, which one?", SAID),
            "Wait, which one?"
        );
        assert_eq!(own("Here is the whole story, okay.", SAID), "okay.");
        assert_eq!(
            own("The api session started this morning goodbye", SAID),
            "goodbye"
        );
        assert_eq!(own("The story is long.", SAID), "The story is long.");
        assert_eq!(own("What needs me?", ""), "What needs me?");
        assert_eq!(
            judge(
                "Here is the whole story the api session wait which one",
                SAID
            ),
            Verdict::Interrupt
        );
        assert_eq!(
            judge("here is the whole story okay", SAID),
            Verdict::Acknowledgement
        );
    }
}
