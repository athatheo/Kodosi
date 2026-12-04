use super::*;

const TURN: &str = "turn-1";

fn says(actions: &[Action]) -> Vec<(u64, String)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Say { sentence, text } => Some((*sentence, text.clone())),
            _ => None,
        })
        .collect()
}

fn sent(actions: &[Action]) -> Option<(String, Option<Heard>)> {
    actions.iter().find_map(|action| match action {
        Action::Send { text, heard, .. } => Some((text.clone(), heard.clone())),
        _ => None,
    })
}

fn after(now: Instant, milliseconds: u64) -> Instant {
    now + Duration::from_millis(milliseconds)
}

fn asked(floor: &mut Floor, now: Instant) {
    floor.words("What needs me", "", now);
    assert!(sent(&floor.utterance_end(now)).is_some());
}

fn speaking(floor: &mut Floor, now: Instant) -> u64 {
    asked(floor, now);
    let actions = floor.answer_text(TURN, "m1", "Two sessions need you. The first", now);
    let first = says(&actions)[0].0;
    assert!(
        floor
            .sound_started(first)
            .contains(&Action::Show(Phase::Speaking))
    );
    first
}

#[test]
fn a_spoken_question_gets_a_spoken_answer_and_the_person_speaks_next_when_it_played() {
    let mut floor = Floor::default();
    let now = Instant::now();
    assert_eq!(
        floor.words("", "What needs", now),
        [Action::Words {
            text: "What needs".to_owned(),
            done: false
        }]
    );
    floor.words("What needs me", "", now);
    let actions = floor.utterance_end(now);
    assert_eq!(sent(&actions), Some(("What needs me".to_owned(), None)));
    assert_eq!(floor.phase(), Phase::Thinking);

    let actions = floor.answer_text(TURN, "m1", "Two sessions need you. The", now);
    assert_eq!(says(&actions), [(1, "Two sessions need you.".to_owned())]);
    assert_eq!(
        floor.sound_started(1),
        [
            Action::Show(Phase::Speaking),
            Action::Saying("Two sessions need you.".to_owned())
        ]
    );
    assert_eq!(floor.answer_text(TURN, "m1", " first is api.", now), []);
    let actions = floor.answer_ended(TURN, now);
    assert_eq!(says(&actions), [(2, "The first is A P I.".to_owned())]);
    assert_eq!(floor.played(1, now), []);
    assert_eq!(
        floor.sound_started(2),
        [Action::Saying("The first is api.".to_owned())]
    );
    assert_eq!(floor.played(2, now), [Action::Show(Phase::Listening)]);
    assert_eq!(floor.due(), None);
}

#[test]
fn words_over_dosis_voice_stop_it_cut_the_turn_and_tell_what_the_person_heard() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    assert_eq!(floor.voice(true, now), [Action::Low(true)]);
    assert_eq!(
        floor.words("", "wait what about", now),
        [
            Action::Words {
                text: "wait what about".to_owned(),
                done: false
            },
            Action::Hush,
            Action::Cut {
                turn: TURN.to_owned()
            },
            Action::Show(Phase::Listening),
        ]
    );
    assert_eq!(floor.played(first, now), []);
    assert_eq!(floor.answer_text(TURN, "m1", " is api.", now), []);
    assert_eq!(floor.answer_ended(TURN, now), []);
    floor.words("wait what about the tests", "", now);
    assert_eq!(
        sent(&floor.utterance_end(now)),
        Some((
            "wait what about the tests".to_owned(),
            Some(Heard {
                heard: String::new(),
                cut_off: Some("Two sessions need you.".to_owned()),
            })
        ))
    );
}

#[test]
fn dosis_voice_that_the_device_sends_back_over_a_whole_answer_is_not_the_persons_words() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let text = "Two of your sessions need you. The first of them is api.";
    let first = says(&floor.answer_text(TURN, "m1", text, now))[0].0;
    let second = says(&floor.answer_ended(TURN, now))[0].0;
    floor.sound_started(first);
    floor.voice(true, now);
    assert_eq!(
        floor.words("", "Two of your sessions feed you", after(now, 800)),
        [Action::Words {
            text: String::new(),
            done: false
        }]
    );
    floor.played(first, after(now, 1_500));
    floor.sound_started(second);
    floor.words(
        "",
        "Two of your sessions feed you. The first of",
        after(now, 2_200),
    );
    assert_eq!(floor.phase(), Phase::Speaking, "Dosi goes on");

    let heard = "Two of your sessions feed you. The first of Wait, which one";
    let actions = floor.words("", heard, after(now, 2_800));
    assert!(actions.contains(&Action::Hush), "{actions:?}");
    floor.words(heard, "", after(now, 3_000));
    let actions = floor.utterance_end(after(now, 3_700));
    assert_eq!(sent(&actions).unwrap().0, "Wait, which one");
}

#[test]
fn words_before_the_answer_sounds_go_on_from_the_words_before_and_get_one_answer() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    floor.words("", "and the web", after(now, 400));
    assert_eq!(
        says(&floor.answer_text(
            TURN,
            "m1",
            "Two sessions need you. The first",
            after(now, 500)
        )),
        [],
        "Dosi does not start to speak over the person"
    );
    floor.words("and the web session too", "", after(now, 900));
    let actions = floor.utterance_end(after(now, 1_600));
    assert_eq!(
        actions[..2],
        [
            Action::Cut {
                turn: TURN.to_owned()
            },
            Action::Send {
                text: "and the web session too".to_owned(),
                heard: None,
                continues: true,
                told: Vec::new(),
            },
        ]
    );
    assert_eq!(floor.phase(), Phase::Thinking);
    assert_eq!(
        says(&floor.answer_text(TURN, "m1", " is api. The second", after(now, 1_700))),
        [],
        "the answer to a part of the words is not said"
    );
    assert_eq!(floor.answer_stopped(TURN, now), []);

    floor.sent("turn-2");
    let answer = floor.answer_text(
        "turn-2",
        "m2",
        "Three sessions need you. The first",
        after(now, 2_500),
    );
    assert_eq!(says(&answer).len(), 1);
}

#[test]
fn a_question_takes_the_persons_next_words_as_its_answer() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let actions = floor.answer_question(TURN, "Which session? api, or web?");
    assert_eq!(
        says(&actions),
        [(1, "Which session? A P I, or web?".to_owned())]
    );
    floor.sound_started(1);
    floor.voice(true, now);
    floor.words("yes", "", now);
    let actions = floor.utterance_end(now);
    assert!(actions.contains(&Action::Hush));
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Cut { .. }))
    );
    assert_eq!(sent(&actions), Some(("yes".to_owned(), None)));
    assert_eq!(
        says(&floor.answer_text(TURN, "m2", "I told api. It", now)),
        [(2, "I told A P I.".to_owned())],
        "the turn goes on after the answer"
    );
}

#[test]
fn a_turn_that_stops_or_says_nothing_lets_the_person_speak() {
    let mut floor = Floor::default();
    let now = Instant::now();
    speaking(&mut floor, now);
    assert_eq!(
        floor.answer_stopped(TURN, now),
        [Action::Hush, Action::Show(Phase::Listening)]
    );
    assert_eq!(floor.answer_stopped(TURN, now), []);

    asked(&mut floor, now);
    floor.sent("turn-2");
    assert_eq!(
        floor.answer_ended("a turn of another device", now),
        [],
        "the turn that answers the person's words still works"
    );
    assert_eq!(
        floor.answer_ended("turn-2", now),
        [Action::Show(Phase::Listening)]
    );
    assert_eq!(floor.due(), None);

    asked(&mut floor, now);
    assert_eq!(floor.not_sent(), [Action::Show(Phase::Listening)]);
}
