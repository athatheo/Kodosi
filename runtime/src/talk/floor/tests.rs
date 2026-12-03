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

fn fills(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Fill { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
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
fn the_voice_gets_at_most_two_sentences_before_their_sound() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let actions = floor.answer_text(TURN, "m1", "One is done. Two wait. Three run. Four", now);
    assert_eq!(says(&actions).len(), 2);
    floor.sound_started(1);
    assert_eq!(says(&floor.played(1, now)), [(3, "Three run.".to_owned())]);
}

#[test]
fn a_pause_in_the_text_and_a_step_give_the_finished_words_to_the_voice() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    assert_eq!(floor.answer_text(TURN, "m1", "Let me look.", now), []);
    assert_eq!(floor.due(), Some(after(now, 250)));
    assert_eq!(
        says(&floor.tick(true, after(now, 250))),
        [(1, "Let me look.".to_owned())]
    );
    assert_eq!(floor.answer_text(TURN, "m1", " I read api", now), []);
    assert_eq!(floor.answer_step(TURN, "I read the session api.", now), []);
    assert_eq!(says(&floor.tick(true, after(now, 300))), []);
    assert_eq!(
        says(&floor.tick(true, after(now, 400))),
        [(2, "I read A P I".to_owned())],
        "text with no clear end goes a moment after the step"
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 5_000))),
        [] as [String; 0]
    );
}

#[test]
fn lines_fill_a_long_wait_a_few_times_and_name_the_step_that_runs() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    assert_eq!(
        fills(&floor.tick(true, after(now, 1_500))),
        [] as [String; 0]
    );
    assert_eq!(fills(&floor.tick(true, after(now, 1_600))), ["Hmm."]);
    assert_eq!(floor.phase(), Phase::Thinking);

    floor.answer_step(TURN, "I read the session api.", after(now, 2_000));
    assert_eq!(
        fills(&floor.tick(true, after(now, 3_000))),
        [] as [String; 0]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 3_100))),
        ["I read the session api."]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 8_100))),
        ["Let me think."]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 28_000))),
        [] as [String; 0]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 28_100))),
        ["Still working on it."],
        "a person who does not see the screen hears that Dosi still works"
    );
    floor.answer_step(TURN, "I run the tests of api.", after(now, 40_000));
    assert_eq!(
        fills(&floor.tick(true, after(now, 58_000))),
        [] as [String; 0]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 58_100))),
        ["I run the tests of api."]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 118_000))),
        [] as [String; 0],
        "long work says less and less often that it goes on"
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 118_100))),
        ["This takes a little longer."]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 238_000))),
        [] as [String; 0]
    );

    let mut floor = Floor::default();
    asked(&mut floor, now);
    floor.answer_step(TURN, "I look at the sessions.", after(now, 100));
    assert_eq!(
        fills(&floor.tick(true, after(now, 400))),
        ["I look at the sessions."],
        "a step says its line before the wait for a thought ends"
    );
}

#[test]
fn the_persons_voice_lowers_a_line_of_the_talk_and_their_words_stop_it() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    assert_eq!(fills(&floor.tick(true, after(now, 1_600))), ["Hmm."]);
    assert_eq!(
        floor.voice(true, after(now, 1_650)),
        [],
        "the line does not sound yet"
    );
    floor.voice(false, after(now, 1_700));
    floor.sound_started(LINE);

    assert_eq!(floor.voice(true, after(now, 1_800)), [Action::Low(true)]);
    assert_eq!(
        floor.words("", "And", after(now, 1_900)),
        [Action::Words {
            text: "And".to_owned(),
            done: false
        }],
        "one word can be a wrong word of the recognizer"
    );
    let actions = floor.words("", "And the tests", after(now, 2_000));
    assert_eq!(actions[1..], [Action::Hush, Action::Low(false)]);
    assert_eq!(
        floor
            .words("", "And the tests of api", after(now, 2_200))
            .len(),
        1,
        "the line stops once"
    );
}

#[test]
fn a_line_goes_on_when_a_sentence_of_the_answer_waits_behind_it() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    assert_eq!(fills(&floor.tick(true, after(now, 1_600))), ["Hmm."]);
    floor.sound_started(LINE);
    let given =
        says(&floor.answer_text(TURN, "m1", "Two sessions need you. The", after(now, 1_700)));
    assert_eq!(given.len(), 1);

    floor.voice(true, after(now, 1_800));
    let actions = floor.words("", "And the tests", after(now, 2_000));
    assert!(
        !actions.contains(&Action::Hush),
        "the first sentence of the answer must not go with the line"
    );
}

#[test]
fn news_that_the_person_spoke_over_comes_again_and_dosi_does_not_learn_of_it_yet() {
    const NEWS: &str = "The session api waits for you.";
    let mut floor = Floor::default();
    let now = Instant::now();
    floor.news(NEWS, now);
    assert_eq!(fills(&floor.tick(true, after(now, 500))), [NEWS]);
    floor.sound_started(LINE);

    floor.voice(true, after(now, 900));
    let actions = floor.words("", "Open the project", after(now, 1_200));
    assert!(actions.contains(&Action::Hush));
    floor.words("Open the project web", "", after(now, 1_800));
    floor.voice(false, after(now, 1_900));
    let actions = floor.utterance_end(after(now, 2_600));
    assert_eq!(told(&actions), [] as [&str; 0]);

    floor.sent(TURN);
    floor.tick(true, after(now, 4_200));
    let first = says(&floor.answer_text(TURN, "m1", "It is open.", after(now, 4_300)));
    assert_eq!(first, []);
    let first = says(&floor.answer_ended(TURN, after(now, 4_400)))[0].0;
    floor.sound_started(first);
    floor.played(first, after(now, 5_000));
    let again = (5_000..13_000)
        .step_by(100)
        .flat_map(|at| fills(&floor.tick(true, after(now, at))))
        .collect::<Vec<_>>();
    assert_eq!(again, [NEWS]);
}

#[test]
fn the_echo_of_a_line_is_not_the_persons_words() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    assert_eq!(fills(&floor.tick(true, after(now, 1_600))), ["Hmm."]);
    floor.words("Hmm", "", after(now, 2_000));
    assert_eq!(sent(&floor.utterance_end(after(now, 2_100))), None);
    floor.voice(true, after(now, 2_300));
    floor.words("And the tests", "", after(now, 2_500));
    assert!(sent(&floor.utterance_end(after(now, 2_600))).is_some());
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
fn an_answer_that_already_ended_is_not_cut_but_the_person_heard_a_part() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    let second = says(&floor.answer_ended(TURN, now))[0].0;
    floor.played(first, now);
    floor.sound_started(second);
    floor.voice(true, after(now, 1_800));
    let actions = floor.words("", "no stop", after(now, 2_000));
    assert!(actions.contains(&Action::Hush));
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Cut { .. }))
    );
    assert_eq!(
        sent(&floor.utterance_end(after(now, 2_100))).unwrap().1,
        Some(Heard {
            heard: "Two sessions need you.".to_owned(),
            cut_off: Some("The first".to_owned()),
        })
    );
}

#[test]
fn a_short_yes_or_dosis_own_echo_lets_dosi_go_on_at_full_voice() {
    let mut floor = Floor::default();
    let now = Instant::now();
    speaking(&mut floor, now);
    assert_eq!(floor.voice(true, now), [Action::Low(true)]);
    floor.words("mm-hm", "", now);
    assert_eq!(
        floor.utterance_end(now),
        [
            Action::Low(false),
            Action::Words {
                text: String::new(),
                done: true
            }
        ]
    );
    floor.words("sessions need you", "", now);
    assert_eq!(sent(&floor.utterance_end(now)), None);
    assert_eq!(floor.phase(), Phase::Speaking);

    assert_eq!(floor.voice(true, now), [Action::Low(true)]);
    assert_eq!(floor.voice(false, after(now, 300)), []);
    assert_eq!(floor.tick(true, after(now, 900)), []);
    assert_eq!(
        floor.tick(true, after(now, 1_000)),
        [Action::Low(false)],
        "a noise with no words"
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
fn the_last_words_of_dosis_voice_that_come_back_after_the_answer_are_no_new_message() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let first = says(&floor.answer_question(TURN, "Do you want me to approve api?"))[0].0;
    floor.sound_started(first);
    floor.played(first, after(now, 2_000));
    floor.tick(true, after(now, 2_600));
    assert_eq!(floor.phase(), Phase::Listening);

    floor.words("", "want me to approve API", after(now, 2_700));
    assert_eq!(sent(&floor.utterance_end(after(now, 3_500))), None);

    floor.said_last = Some((
        "Do you want me to approve api?".to_owned(),
        after(now, 4_000),
    ));
    floor.voice(true, after(now, 4_300));
    floor.words("", "Do you want me to approve API yes", after(now, 4_500));
    let actions = floor.utterance_end(after(now, 5_300));
    assert_eq!(sent(&actions).unwrap().0, "yes");

    floor.said_last = Some((
        "Which session? api, web, or both?".to_owned(),
        after(now, 6_000),
    ));
    floor.voice(true, after(now, 6_200));
    floor.words("both", "", after(now, 6_600));
    let actions = floor.utterance_end(after(now, 7_300));
    assert_eq!(sent(&actions).unwrap().0, "both");
}

#[test]
fn words_with_no_voice_do_not_stop_dosi() {
    let mut floor = Floor::default();
    let now = Instant::now();
    speaking(&mut floor, now);
    let actions = floor.words("", "If it's sessions feed you", after(now, 800));
    assert!(!actions.contains(&Action::Hush), "{actions:?}");
    assert_eq!(sent(&floor.utterance_end(after(now, 2_800))), None);
    assert_eq!(floor.phase(), Phase::Speaking);
}

#[test]
fn words_before_the_persons_voice_are_dosis_and_do_not_go_with_theirs() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let text = "The api session started this morning and ran the tests twice.";
    floor.answer_text(TURN, "m1", text, now);
    let first = says(&floor.answer_ended(TURN, now))[0].0;
    floor.sound_started(first);
    floor.words("", "The happy session started", after(now, 1_200));
    floor.played(first, after(now, 3_000));
    floor.voice(true, after(now, 3_400));
    floor.words(
        "",
        "The happy session started tell me more",
        after(now, 4_000),
    );
    assert_eq!(floor.utterance.own(), "tell me more");
    let again = "The API session started this morning tell me more";
    floor.words("", again, after(now, 4_300));
    let actions = floor.utterance_end(after(now, 5_000));
    assert_eq!(sent(&actions).unwrap().0, "tell me more");
}

#[test]
fn dosis_voice_is_full_again_when_the_persons_words_went() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    assert_eq!(floor.voice(true, after(now, 900)), [Action::Low(true)]);
    floor.played(first, after(now, 1_000));
    floor.tick(true, after(now, 1_600));
    floor.words("And the tests", "", after(now, 1_700));
    floor.voice(false, after(now, 1_800));
    floor.tick(true, after(now, 2_500));
    let actions = floor.utterance_end(after(now, 2_600));
    assert!(actions.contains(&Action::Low(false)), "{actions:?}");
}

#[test]
fn a_wait_goes_on_when_dosis_first_words_stop_before_a_sentence_is_whole() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    floor.answer_text(TURN, "m1", "Two of your", after(now, 1_000));
    assert_eq!(
        fills(&floor.tick(true, after(now, 1_600))),
        [] as [String; 0]
    );
    assert!(floor.due().is_some(), "the talk still looks at the wait");
    assert_eq!(
        fills(&floor.tick(false, after(now, 21_600))),
        ["I can't reach your computer. I keep trying."]
    );
}

#[test]
fn a_word_that_tells_dosi_to_wait_stops_its_voice_also_when_it_ends() {
    let mut floor = Floor::default();
    let now = Instant::now();
    speaking(&mut floor, now);
    floor.voice(true, now);
    assert!(
        !floor
            .words("pause", "", after(now, 300))
            .contains(&Action::Hush)
    );
    let actions = floor.utterance_end(after(now, 1_000));
    assert!(actions.contains(&Action::Hush), "{actions:?}");
    assert_eq!(sent(&actions), None);
}

#[test]
fn one_finished_word_over_dosis_voice_stops_it_and_goes_to_dosi() {
    let mut floor = Floor::default();
    let now = Instant::now();
    speaking(&mut floor, now);
    floor.voice(true, now);
    assert_eq!(floor.words("tests", "", now).len(), 1);
    let actions = floor.utterance_end(now);
    assert!(actions.contains(&Action::Hush));
    assert_eq!(sent(&actions).unwrap().0, "tests");
}

#[test]
fn words_while_dosi_works_after_a_part_of_the_answer_go_to_dosi_and_cut_nothing() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    floor.played(first, after(now, 1_000));
    floor.tick(true, after(now, 1_600));
    assert_eq!(floor.phase(), Phase::Thinking);

    floor.words("and the web session too", "", after(now, 2_000));
    let actions = floor.utterance_end(after(now, 2_700));
    assert_eq!(sent(&actions).unwrap().0, "and the web session too");
    assert!(!actions.iter().any(|action| matches!(
        action,
        Action::Hush
            | Action::Cut { .. }
            | Action::Send {
                continues: true,
                ..
            }
    )));
    assert_eq!(floor.phase(), Phase::Thinking);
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
fn an_answer_waits_for_the_first_word_of_a_voice_that_starts_before_its_first_sound() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    floor.voice(true, after(now, 300));
    let text = "Two sessions need you. The first";
    assert_eq!(
        says(&floor.answer_text(TURN, "m1", text, after(now, 500))),
        []
    );
    floor.words("", "and the web", after(now, 800));
    assert_eq!(says(&floor.tick(true, after(now, 1_200))), []);
    let actions = floor.utterance_end(after(now, 2_000));
    assert!(
        matches!(
            &actions[1],
            Action::Send {
                continues: true,
                ..
            }
        ),
        "{actions:?}"
    );

    floor.sent("turn-2");
    floor.voice(true, after(now, 3_000));
    assert_eq!(
        says(&floor.answer_text("turn-2", "m2", text, after(now, 3_200))),
        []
    );
    assert_eq!(fills(&floor.tick(true, after(now, 3_700))), [] as [&str; 0]);
    assert_eq!(says(&floor.tick(true, after(now, 3_900))).len(), 1);
}

#[test]
fn words_that_the_recognizer_settles_after_they_went_are_not_new_words() {
    let mut floor = Floor::default();
    let now = Instant::now();
    assert!(floor.takes(0.4, 1.9));
    floor.words("", "what needs me", now);
    assert!(sent(&floor.utterance_end(now)).is_some());
    assert!(!floor.takes(0.4, 2.0), "the same sound, settled late");
    assert!(floor.takes(1.9, 3.0));
}

#[test]
fn an_answer_that_ends_while_other_words_wait_for_theirs_shows_that_dosi_works() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    floor.sent(TURN);
    floor.played(first, after(now, 1_000));
    floor.tick(true, after(now, 1_600));
    floor.words("and the web session too", "", after(now, 2_000));
    assert!(sent(&floor.utterance_end(after(now, 2_700))).is_some());
    floor.sent("turn-2");

    let last = says(&floor.answer_ended(TURN, after(now, 3_000)))[0].0;
    floor.sound_started(last);
    let actions = floor.played(last, after(now, 3_500));
    assert!(
        actions.contains(&Action::Show(Phase::Thinking)),
        "{actions:?}"
    );
    assert!(!actions.contains(&Action::Show(Phase::Listening)));
    assert_eq!(fills(&floor.tick(true, after(now, 5_100))), ["Hmm."]);

    assert_eq!(
        floor.answer_ended("turn-2", after(now, 6_000)),
        [Action::Show(Phase::Listening)]
    );
}

#[test]
fn a_short_yes_before_the_answer_sounds_changes_nothing() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    floor.words("Okay", "", after(now, 400));
    assert_eq!(
        says(&floor.answer_text(
            TURN,
            "m1",
            "Two sessions need you. The first",
            after(now, 500)
        )),
        []
    );
    let actions = floor.utterance_end(after(now, 1_200));
    assert_eq!(sent(&actions), None);
    assert_eq!(
        says(&actions).len(),
        1,
        "the sentence that waited for the person's words"
    );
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

#[test]
fn a_sentence_that_the_voice_did_not_say_is_not_heard() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    let second = says(&floor.answer_text(TURN, "m1", " is api. The second is web. The", now))[0].0;
    let third = says(&floor.played(first, now))[0].0;
    assert_eq!(floor.failed(second, now), []);
    floor.sound_started(third);
    floor.voice(true, now);
    floor.words("", "no wait", now);
    floor.words("no wait", "", now);
    assert_eq!(
        sent(&floor.utterance_end(now)).unwrap().1,
        Some(Heard {
            heard: "Two sessions need you.".to_owned(),
            cut_off: Some("The second is web.".to_owned()),
        })
    );
}

#[test]
fn a_step_that_comes_before_the_end_of_dosis_text_does_not_cut_the_sentence() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    assert_eq!(floor.answer_text(TURN, "m1", "Okay, I approve", now), []);
    assert_eq!(
        floor.answer_step(TURN, "Pressing keys in the session api.", now),
        []
    );
    let mut actions = floor.answer_text(TURN, "m1", " it.", after(now, 150));
    actions.extend(floor.answer_text_end(TURN, "m1"));
    assert_eq!(says(&actions), [(1, "Okay, I approve it.".to_owned())]);
    assert_eq!(says(&floor.tick(true, after(now, 600))), []);
}

#[test]
fn long_work_after_dosis_own_words_names_the_step_that_runs() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.answer_text(TURN, "m1", "Okay, I start an agent on it.", now);
    floor.answer_step(TURN, "Waiting for the session fix.", now);
    let first = says(&floor.tick(true, after(now, 250)))[0].0;
    floor.sound_started(first);
    floor.played(first, after(now, 2_000));
    assert_eq!(
        floor.tick(true, after(now, 2_600)),
        [Action::Show(Phase::Thinking)]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 22_600))),
        ["Waiting for the session fix."]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 52_600))),
        ["Still working on it."]
    );
}

#[test]
fn an_answer_with_nothing_for_a_voice_tells_that_it_is_in_the_chat() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let code = "```sh\ngh pr view 88\n```\n";
    assert_eq!(says(&floor.answer_text(TURN, "m1", code, now)), []);
    assert_eq!(
        says(&floor.answer_ended(TURN, now)),
        [(1, "The answer is in the chat.".to_owned())]
    );
}

#[test]
fn an_answer_with_no_sound_for_a_moment_shows_that_dosi_works() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    assert_eq!(floor.played(first, now), []);
    assert_eq!(floor.tick(true, after(now, 500)), []);
    assert_eq!(
        floor.tick(true, after(now, 600)),
        [Action::Show(Phase::Thinking)]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 20_500))),
        [] as [String; 0]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 20_600))),
        ["Still working on it."],
        "no line that fills a thought comes after Dosi's own words"
    );
    let second = says(&floor.answer_ended(TURN, now))[0].0;
    assert_eq!(
        floor.sound_started(second),
        [
            Action::Show(Phase::Speaking),
            Action::Saying("The first".to_owned())
        ]
    );
}

#[test]
fn the_person_hears_a_cue_when_their_words_go_to_dosi() {
    let mut floor = Floor::default();
    let now = Instant::now();
    floor.words("What needs me", "", now);
    assert!(floor.utterance_end(now).contains(&Action::Cue(Cue::Heard)));
}

fn spoke(floor: &mut Floor, words: &str, from: Instant) -> Vec<Action> {
    floor.voice(true, from);
    floor.words(words, "", after(from, 800));
    floor.voice(false, after(from, 1_000));
    floor.utterance_end(after(from, 1_500))
}

#[test]
fn the_talk_makes_no_sound_for_a_moment_after_the_persons_words_and_the_answer_waits_too() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let actions = spoke(&mut floor, "What needs me", now);
    assert!(sent(&actions).is_some(), "Dosi starts to work at once");
    assert!(!actions.contains(&Action::Cue(Cue::Heard)));
    floor.sent(TURN);

    let early = floor.answer_text(TURN, "m1", "Two sessions need you. The", after(now, 1_700));
    assert_eq!(says(&early), [], "the person can still go on");
    assert_eq!(
        fills(&floor.tick(true, after(now, 3_200))),
        [] as [&str; 0],
        "no line fills the wait before the person is done"
    );
    let actions = floor.tick(true, after(now, 3_280));
    assert_eq!(actions[0], Action::Cue(Cue::Heard));
    assert_eq!(says(&actions), [(1, "Two sessions need you.".to_owned())]);
}

#[test]
fn a_person_who_goes_on_in_that_moment_hears_nothing_and_gets_one_answer_for_all_words() {
    let mut floor = Floor::default();
    let now = Instant::now();
    spoke(&mut floor, "Check the build", now);
    floor.sent(TURN);

    floor.voice(true, after(now, 2_600));
    floor.words("and the tests of api", "", after(now, 3_000));
    assert_eq!(
        floor.tick(true, after(now, 3_280)),
        [],
        "no cue sounds over the person's words"
    );
    floor.voice(false, after(now, 3_400));
    let actions = floor.utterance_end(after(now, 3_900));
    assert!(actions.contains(&Action::Cut {
        turn: TURN.to_owned()
    }));
    assert!(matches!(
        actions
            .iter()
            .find(|action| matches!(action, Action::Send { .. })),
        Some(Action::Send {
            continues: true,
            ..
        })
    ));
    assert!(!actions.contains(&Action::Cue(Cue::Heard)));
    let cues = (3_900..7_000)
        .step_by(20)
        .flat_map(|at| floor.tick(true, after(now, at)))
        .filter(|action| *action == Action::Cue(Cue::Heard))
        .count();
    assert_eq!(cues, 1);
}

#[test]
fn words_that_did_not_go_are_told_when_the_person_is_done_speaking() {
    const LINE: &str = "Sorry, that did not reach your computer.";
    let mut floor = Floor::default();
    let now = Instant::now();
    spoke(&mut floor, "Check the build", now);
    assert_eq!(
        fills(&floor.unsent(LINE, after(now, 1_500))),
        [] as [&str; 0]
    );
    floor.voice(true, after(now, 3_000));
    floor.voice(false, after(now, 3_100));
    assert_eq!(
        fills(&floor.tick(true, after(now, 3_280))),
        [] as [&str; 0],
        "a sound that could be the person's voice waits for their words"
    );
    let told = (3_280..5_000)
        .step_by(20)
        .flat_map(|at| floor.tick(true, after(now, at)))
        .collect::<Vec<_>>();
    assert_eq!(fills(&told), [LINE]);
    assert!(!told.contains(&Action::Cue(Cue::Heard)));
}

#[test]
fn goodbye_ends_the_talk_and_stops_dosis_voice_but_not_its_work() {
    let mut floor = Floor::default();
    let now = Instant::now();
    speaking(&mut floor, now);
    floor.sent(TURN);
    floor.voice(true, after(now, 200));
    assert_eq!(
        floor.words("", "That's all", after(now, 400)),
        [Action::Words {
            text: "That's all".to_owned(),
            done: false
        }]
    );
    floor.words("That's all, thanks.", "", after(now, 900));
    let actions = floor.utterance_end(after(now, 1_600));
    assert!(actions.contains(&Action::Hush) && actions.contains(&Action::Bye));
    assert_eq!(sent(&actions), None);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Cut { .. }))
    );
}

#[test]
fn stop_ends_the_work_that_dosi_does_for_the_person_and_asks_dosi_nothing() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    floor.words("Never mind.", "", after(now, 2_000));
    let actions = floor.utterance_end(after(now, 2_700));
    assert!(actions.contains(&Action::Cut {
        turn: TURN.to_owned()
    }));
    assert_eq!(sent(&actions), None);
    assert_eq!(floor.phase(), Phase::Listening);
    assert_eq!(
        floor.answer_text(TURN, "m1", "Two sessions need you. The", now),
        []
    );
}

#[test]
fn wait_stops_dosis_voice_and_lets_work_that_says_nothing_go_on() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    floor.words("Hold on.", "", after(now, 1_000));
    let actions = floor.utterance_end(after(now, 1_700));
    assert_eq!(sent(&actions), None);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Cut { .. }))
    );
    let answer = floor.answer_text(TURN, "m1", "Two sessions need you. The", after(now, 2_000));
    assert_eq!(says(&answer).len(), 1, "the answer still comes");
}

#[test]
fn say_that_again_says_the_last_answer_from_its_start_and_asks_dosi_nothing() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    floor.sent(TURN);
    let second = says(&floor.answer_ended(TURN, now))[0].0;
    floor.played(first, after(now, 1_000));
    floor.sound_started(second);
    assert_eq!(
        floor.played(second, after(now, 2_000)),
        [Action::Show(Phase::Listening)]
    );

    floor.words("Say that again, please.", "", after(now, 4_000));
    let actions = floor.utterance_end(after(now, 4_700));
    assert_eq!(sent(&actions), None);
    assert_eq!(
        says(&actions),
        [
            (first, "Two sessions need you.".to_owned()),
            (second, "The first".to_owned())
        ]
    );
    assert!(
        floor
            .sound_started(first)
            .contains(&Action::Show(Phase::Speaking))
    );
    floor.played(first, after(now, 6_000));
    floor.sound_started(second);
    assert_eq!(
        floor.played(second, after(now, 7_000)),
        [Action::Show(Phase::Listening)]
    );
}

#[test]
fn say_that_again_over_dosis_voice_starts_the_answer_again_and_does_not_cut_its_turn() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    floor.sent(TURN);
    floor.voice(true, after(now, 300));
    assert!(
        !floor
            .words("", "Say that", after(now, 500))
            .contains(&Action::Hush),
        "the words can still become a command"
    );
    floor.words("Say that again.", "", after(now, 900));
    let actions = floor.utterance_end(after(now, 1_600));
    assert!(actions.contains(&Action::Hush));
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Cut { .. }))
    );
    assert_eq!(
        says(&actions),
        [(first, "Two sessions need you.".to_owned())]
    );
    let more = floor.answer_ended(TURN, after(now, 1_700));
    assert_eq!(says(&more).len(), 1, "the rest of the answer follows");
}

#[test]
fn stop_can_be_the_answer_to_dosis_question() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    let question = says(&floor.answer_question(TURN, "Stop the session or keep it?"))[0].0;
    floor.sound_started(question);
    floor.played(question, after(now, 2_000));
    floor.words("Stop.", "", after(now, 3_000));
    assert_eq!(
        sent(&floor.utterance_end(after(now, 3_700))).map(|(text, _)| text),
        Some("Stop.".to_owned())
    );
}

#[test]
fn after_dosis_question_the_person_speaks_next() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let question = says(&floor.answer_question(TURN, "Stop the session or keep it?"))[0].0;
    floor.sound_started(question);
    floor.played(question, after(now, 2_000));
    assert_eq!(
        floor.tick(true, after(now, 2_600)),
        [Action::Show(Phase::Listening)]
    );
    assert_eq!(floor.due(), None, "no line tells that Dosi works");
}

#[test]
fn a_stop_of_an_answer_that_dosi_says_again_tells_dosi_nothing() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    floor.sent(TURN);
    let second = says(&floor.answer_ended(TURN, now))[0].0;
    floor.played(first, after(now, 1_000));
    floor.sound_started(second);
    floor.played(second, after(now, 2_000));

    floor.words("Say that again.", "", after(now, 4_000));
    floor.utterance_end(after(now, 4_700));
    floor.sound_started(first);
    floor.voice(true, after(now, 5_300));
    floor.words("Never mind.", "", after(now, 5_500));
    assert!(
        floor
            .utterance_end(after(now, 6_200))
            .contains(&Action::Hush)
    );

    floor.words("How are you", "", after(now, 9_000));
    assert_eq!(
        sent(&floor.utterance_end(after(now, 9_700))),
        Some(("How are you".to_owned(), None)),
        "the person heard the whole answer before"
    );
}

#[test]
fn words_that_are_a_command_to_the_talk_are_whole() {
    let mut floor = Floor::default();
    let now = Instant::now();
    floor.words("", "Good", now);
    assert!(!floor.told());
    floor.words("", "Goodbye.", now);
    assert!(floor.told());
    floor.utterance_end(now);

    floor.words("", "What", now);
    assert!(!floor.told(), "most questions start so");
}

#[test]
fn a_computer_that_does_not_take_the_words_is_named_and_no_line_says_that_dosi_thinks() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.sent(TURN);
    assert_eq!(floor.awaits(), Some(TURN));
    assert_eq!(
        fills(&floor.tick(false, after(now, 1_600))),
        [] as [String; 0],
        "the words travel for a moment"
    );
    assert_eq!(
        fills(&floor.tick(false, after(now, 4_000))),
        ["I can't reach your computer. I keep trying."]
    );
    assert_eq!(
        fills(&floor.tick(false, after(now, 33_900))),
        [] as [String; 0]
    );
    assert_eq!(
        fills(&floor.tick(false, after(now, 34_000))),
        ["I still can't reach your computer."]
    );
    assert_eq!(
        fills(&floor.tick(true, after(now, 94_000))),
        ["Still working on it."]
    );
}

fn told(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .find_map(|action| match action {
            Action::Send { told, .. } => Some(told.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn the_voice_says_news_in_a_quiet_moment_and_dosi_learns_of_it_with_the_next_words() {
    const NEWS: &str = "The session api waits for you.";
    let mut floor = Floor::default();
    let now = Instant::now();
    floor.news(NEWS, now);
    assert_eq!(floor.due(), Some(after(now, 500)));
    assert_eq!(fills(&floor.tick(true, after(now, 500))), [NEWS]);
    assert_eq!(floor.due(), None);

    floor.words("", "The session", after(now, 1_500));
    assert_eq!(floor.utterance.own(), "", "the device sends the voice back");
    floor.voice(true, after(now, 3_800));
    floor.words("What does it want", "", after(now, 4_000));
    let actions = floor.utterance_end(after(now, 5_000));
    assert_eq!(told(&actions), [NEWS]);

    floor.words("And now", "", after(now, 6_000));
    assert_eq!(
        told(&floor.utterance_end(after(now, 7_000))),
        [] as [&str; 0]
    );
}

#[test]
fn news_waits_while_the_person_speaks_or_dosi_answers_and_old_news_is_left_out() {
    let mut floor = Floor::default();
    let now = Instant::now();
    floor.words("", "What needs", now);
    floor.news("The session api waits for you.", now);
    assert_eq!(fills(&floor.tick(true, after(now, 500))), [] as [&str; 0]);
    floor.words("What needs me", "", after(now, 600));
    assert!(sent(&floor.utterance_end(after(now, 900))).is_some());
    floor.sent(TURN);
    floor.news("The session web is done.", after(now, 1_000));
    floor.news("The session api waits for you.", after(now, 1_000));

    let said = says(&floor.answer_text(TURN, "m1", "Two sessions need you.", after(now, 1_100)));
    assert_eq!(said, []);
    let first = says(&floor.answer_ended(TURN, after(now, 1_200)))[0].0;
    floor.sound_started(first);
    assert_eq!(fills(&floor.tick(true, after(now, 1_500))), [] as [&str; 0]);
    floor.played(first, after(now, 3_000));
    assert_eq!(floor.phase(), Phase::Listening);

    assert_eq!(
        fills(&floor.tick(true, after(now, 3_500))),
        ["The session web is done."]
    );
    assert_eq!(fills(&floor.tick(true, after(now, 4_000))), [] as [&str; 0]);
    assert_eq!(
        fills(&floor.tick(true, after(now, 6_000))),
        ["The session api waits for you."]
    );

    floor.words("", "And", after(now, 7_000));
    floor.news("The session web failed.", after(now, 7_000));
    assert_eq!(
        fills(&floor.tick(true, after(now, 7_000 + 121_000))),
        [] as [&str; 0]
    );
    assert_eq!(floor.news_at, None);
}
