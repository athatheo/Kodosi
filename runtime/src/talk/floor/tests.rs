use super::*;

const TURN: &str = "turn-1";

fn says(actions: &[Action]) -> Vec<(u64, String)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Say { sentence, text, .. } => Some((*sentence, text.clone())),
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
    let actions = floor.answer_text(TURN, "m1", "Two sessions need you. The first", None, now);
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

    let actions = floor.answer_text(TURN, "m1", "Two sessions need you. The", None, now);
    assert_eq!(says(&actions), [(1, "Two sessions need you.".to_owned())]);
    assert_eq!(
        floor.sound_started(1),
        [
            Action::Show(Phase::Speaking),
            Action::Saying("Two sessions need you.".to_owned())
        ]
    );
    assert_eq!(
        floor.answer_text(TURN, "m1", " first is api.", None, now),
        []
    );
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
fn a_soniox_direction_applies_once_across_streamed_blocks_and_never_to_captions() {
    let mut floor = Floor::new(true);
    let now = Instant::now();
    assert!(
        floor
            .answer_text(TURN, "first", "你", Some(Emotion::Warm), now)
            .is_empty()
    );
    let first = floor.answer_text(TURN, "first", "好。", Some(Emotion::Warm), now);
    assert!(
        matches!(&first[..], [Action::Say { sentence: 1, text, emotion: Some(Emotion::Warm) }] if text == "你好。")
    );
    assert!(
        floor
            .sound_started(1)
            .contains(&Action::Saying("你好。".into()))
    );
    let second = floor.answer_text(TURN, "second", "好！", Some(Emotion::Excited), now);
    assert!(matches!(&second[..], [Action::Say { text, emotion: None, .. }] if text == "好！"));
}

#[test]
fn a_late_unspaced_phrase_still_interrupts_the_current_answer() {
    for words in ["我想问别的", "違う話をしよう"] {
        let mut floor = Floor::new(true);
        let now = Instant::now();
        speaking(&mut floor, now);
        floor.voice(true, now);
        floor.voice(false, after(now, 200));
        let later = after(now, 1900);
        assert!(floor.words("", words, later).contains(&Action::Hush));
        assert_eq!(sent(&floor.utterance_end(later)).unwrap().0, words);
    }
}

#[test]
fn a_caseless_second_sentence_releases_the_first_before_the_turn_finishes() {
    let mut floor = Floor::new(true);
    let first = floor.answer_text(TURN, "one", "끝났어요. 다음으로", None, Instant::now());
    assert_eq!(says(&first), [(1, "끝났어요.".into())]);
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
    assert_eq!(floor.answer_text(TURN, "m1", " is api.", None, now), []);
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
fn a_cloud_stop_interrupts_audio_once_and_never_submits_the_command_as_a_message() {
    for (draft, confirmed) in [("Σταμάτα", "Σταμάτα."), ("停", "停。")] {
        let mut floor = Floor::new(true);
        let now = Instant::now();
        speaking(&mut floor, now);
        floor.voice(true, now);
        let first = floor.words("", draft, now);
        assert!(first.contains(&Action::Hush));
        assert!(sent(&first).is_none());
        let mut final_actions = floor.words("", confirmed, now);
        final_actions.extend(floor.utterance_end(now));
        assert!(!final_actions.contains(&Action::Hush));
        assert!(sent(&final_actions).is_none());
        assert_eq!(floor.phase(), Phase::Listening);
    }
}

#[test]
fn dosis_voice_that_the_device_sends_back_over_a_whole_answer_is_not_the_persons_words() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let text = "Two of your sessions need you. The first of them is api.";
    let first = says(&floor.answer_text(TURN, "m1", text, None, now))[0].0;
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
            None,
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
        says(&floor.answer_text(TURN, "m1", " is api. The second", None, after(now, 1_700))),
        [],
        "the answer to a part of the words is not said"
    );
    assert_eq!(floor.answer_stopped(TURN, now), []);

    floor.sent("turn-2");
    let answer = floor.answer_text(
        "turn-2",
        "m2",
        "Three sessions need you. The first",
        None,
        after(now, 2_500),
    );
    assert_eq!(says(&answer).len(), 1);
}

#[test]
fn resumed_voice_holds_an_unplayed_answer_until_words_or_noise_are_resolved() {
    for continued in [true, false] {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.sent(TURN);
        let queued = floor.answer_text(TURN, "reply", "First. Second. Third", None, after(now, 90));
        let ids = says(&queued);
        assert_eq!(ids.len(), 2);
        assert_eq!(floor.voice(true, after(now, 180)), [Action::Hush]);
        for (id, _) in &ids {
            assert!(floor.sound_started(*id).is_empty());
            assert!(floor.played(*id, after(now, 220)).is_empty());
        }
        assert!(says(&floor.tick(true, after(now, 1200))).is_empty());
        floor.voice(false, after(now, 1300));
        if continued {
            floor.words("and the tests too", "", after(now, 2100));
            let actions = floor.utterance_end(after(now, 3500));
            assert!(actions.contains(&Action::Cut {
                turn: TURN.to_owned()
            }));
            assert!(actions.iter().any(|step| matches!(
                step,
                Action::Send {
                    continues: true,
                    ..
                }
            )));
        } else {
            let again = says(&floor.tick(true, after(now, 3000)));
            assert_eq!(again.len(), ids.len());
            for ((next, text), (old, original)) in again.into_iter().zip(ids) {
                assert_ne!(next, old);
                assert_eq!(text, original);
            }
        }
    }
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
    floor.voice(false, now);
    let actions = floor.utterance_end(now + SOUND_AFTER);
    assert!(actions.contains(&Action::Hush));
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::Cut { .. }))
    );
    assert_eq!(sent(&actions), Some(("yes".to_owned(), None)));
    assert_eq!(
        says(&floor.answer_text(TURN, "m2", "I told api. It", None, now)),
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
fn a_settled_question_gets_one_prompt_cue_and_the_first_available_sentence() {
    for (settled, response) in [
        (SOUND_AFTER / 4, SOUND_AFTER / 2),
        (SOUND_AFTER / 2, SOUND_AFTER + Duration::from_millis(50)),
        (SOUND_AFTER, SOUND_AFTER + Duration::from_millis(100)),
    ] {
        let mut floor = Floor::default();
        let now = Instant::now();
        floor.voice(true, now);
        floor.words("What needs me", "", now);
        floor.voice(false, now);
        let dispatch = floor.utterance_end(now + settled);
        assert!(sent(&dispatch).is_some());
        assert!(!dispatch.contains(&Action::Cue(Cue::Heard)));
        floor.sent(TURN);
        let mut heard = floor.accepted().into_iter().collect::<Vec<_>>();
        if response > SOUND_AFTER {
            heard.extend(floor.tick(true, now + SOUND_AFTER));
            assert_eq!(heard, [Action::Cue(Cue::Heard)]);
        }
        heard.extend(floor.answer_text(
            TURN,
            "m",
            "Your Mac is ready. The next",
            None,
            now + response,
        ));
        if response < SOUND_AFTER {
            assert!(heard.is_empty());
            heard.extend(floor.tick(true, now + SOUND_AFTER));
        }
        assert_eq!(
            heard,
            [
                Action::Cue(Cue::Heard),
                Action::Say {
                    sentence: 1,
                    text: "Your Mac is ready.".to_owned(),
                    emotion: None,
                },
            ]
        );
    }
}

#[test]
fn a_real_answer_supersedes_an_unplayed_wait_line_without_cutting_off_speech() {
    for playing in [true, false] {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.sent(TURN);
        let wait = floor.tick(true, after(now, 1800));
        assert!(matches!(&wait[..], [Action::Fill { .. }]));
        if playing {
            floor.sound_started(LINE);
        }
        assert!(floor.tick(true, after(now, 7200)).is_empty());
        let reply = floor.answer_text(TURN, "m", "Your tests passed. Next", None, after(now, 7300));
        assert_eq!(reply.contains(&Action::Hush), !playing);
        assert_eq!(says(&reply), [(1, "Your tests passed.".to_owned())]);
    }
}

#[test]
fn the_caller_hears_a_failed_send_instead_of_a_success_cue() {
    for delay in [100, 700] {
        let mut floor = Floor::default();
        let now = Instant::now();
        floor.voice(true, now);
        floor.words("What needs me", "", now);
        floor.voice(false, now);
        let mut actions = floor.utterance_end(after(now, delay));
        actions.extend(floor.unsent("Cannot send", after(now, delay)));
        actions.extend(floor.tick(false, after(now, 1000)));
        assert!(!actions.contains(&Action::Cue(Cue::Heard)));
        assert!(actions.contains(&Action::Fill {
            text: "Cannot send".to_owned()
        }));
        assert_eq!(floor.phase(), Phase::Listening);
    }
}

#[test]
fn the_next_step_can_be_heard_on_either_side_of_a_pause_in_the_answer() {
    for before_pause in [true, false] {
        let now = Instant::now();
        let mut floor = Floor::default();
        asked(&mut floor, now);
        floor.sent(TURN);
        let text = "I found the project.";
        let mut actions = floor.answer_text(TURN, "m", text, None, now);
        actions.extend(floor.answer_text_end(TURN, "m"));
        let first = says(&actions)[0].0;
        floor.sound_started(first);
        let step = "Running your tests.";
        if before_pause {
            floor.answer_step(TURN, "step", step, after(now, 600));
        }
        floor.played(first, after(now, 1000));
        let quiet = floor.tick(true, after(now, 1700));
        assert_eq!(quiet, [Action::Show(Phase::Thinking)]);
        if !before_pause {
            floor.answer_step(TURN, "step", step, after(now, 1900));
        }
        assert_eq!(
            floor.tick(true, after(now, 2300)),
            [Action::Fill { text: step.into() }]
        );
        floor.sound_started(LINE);
        floor.played(LINE, after(now, 3600));
        assert!(floor.tick(true, after(now, 3800)).is_empty());
    }
}

fn tick(floor: &mut Floor, reached: bool, now: Instant) -> Vec<Action> {
    let mut actions = floor.tick(reached, now);
    floor.feedback(reached, &mut actions);
    actions
}

fn pulse(actions: &[Action]) -> u64 {
    let [Action::Pulse(id)] = actions else {
        panic!("expected one progress sound, got {actions:?}")
    };
    *id
}

#[test]
fn progress_follows_playback_and_yields_to_the_answer_even_with_late_callbacks() {
    for repeats in 1..=6 {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.sent(TURN);
        assert!(tick(&mut floor, true, after(now, 900)).is_empty());
        assert!(matches!(
            &tick(&mut floor, true, after(now, 1700))[..],
            [Action::Fill { .. }]
        ));
        floor.sound_started(LINE);
        let mut id = LINE;
        for i in 1..=repeats {
            let at = after(now, 1000 + i * 2000);
            floor.played(id, at);
            let next = pulse(&tick(&mut floor, true, at));
            assert_ne!(id, next);
            if id != LINE {
                floor.played(id, at);
            }
            floor.sound_started(next);
            assert!(tick(&mut floor, true, after(at, 1000)).is_empty());
            id = next;
        }
        let at = after(now, 2900 + repeats * 2000);
        let mut reply = floor.answer_text(TURN, "reply", "Your tests passed. Next", None, at);
        floor.feedback(true, &mut reply);
        assert!(matches!(&reply[..], [Action::Say { .. }]));
        let sentence = says(&reply)[0].0;
        floor.played(id, at);
        let during_synthesis = pulse(&tick(&mut floor, true, at));
        let mut started = floor.sound_started(sentence);
        floor.feedback(true, &mut started);
        assert!(started.contains(&Action::StopPulse(during_synthesis)));
        assert!(started.contains(&Action::Show(Phase::Speaking)));
        floor.played(id, at);
        floor.played(during_synthesis, at);
        assert!(tick(&mut floor, true, after(at, 1000)).is_empty());
    }
}

#[test]
fn progress_stops_for_the_caller_or_an_unreachable_computer() {
    for speaking in [true, false] {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.sent(TURN);
        floor.answer_step(TURN, "search", "Looking that up.", now);
        assert!(matches!(
            &tick(&mut floor, true, after(now, 450))[..],
            [Action::Fill { .. }]
        ));
        floor.sound_started(LINE);
        floor.played(LINE, after(now, 1800));
        let first = pulse(&tick(&mut floor, true, after(now, 1800)));
        if speaking {
            let mut actions = floor.voice(true, after(now, 2000));
            floor.feedback(true, &mut actions);
            assert_eq!(actions, [Action::StopPulse(first)]);
            floor.played(first, after(now, 2300));
            assert!(tick(&mut floor, true, after(now, 3500)).is_empty());
        } else {
            floor.played(first, after(now, 3900));
            assert!(tick(&mut floor, false, after(now, 3900)).is_empty());
            assert!(matches!(&tick(&mut floor, false, after(now, 4500))[..],
                [Action::Fill { text }] if text.contains("reach")));
        }
    }
}

#[test]
fn fast_searches_and_other_turns_do_not_announce_work_that_has_finished() {
    for done in [10, 80, 235] {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.sent(TURN);
        floor.answer_step(TURN, "search", "Looking that up.", now);
        floor.step_ended("search");
        floor.answer_step("other", "unrelated", "Reading a file.", after(now, done));
        assert!(tick(&mut floor, true, after(now, 500)).is_empty());
        let reply = floor.answer_text(TURN, "m", "It passed. Next", None, after(now, 600));
        assert!(matches!(&reply[..], [Action::Say { .. }]));
    }
}

#[test]
fn only_an_unheard_announcement_for_the_finished_step_is_cancelled() {
    for playing in [true, false] {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.sent(TURN);
        let line = "Looking that up.";
        floor.answer_step(TURN, "search", line, now);
        assert_eq!(
            tick(&mut floor, true, after(now, 400)),
            [Action::Fill { text: line.into() }]
        );
        if playing {
            floor.sound_started(LINE);
        }
        assert!(floor.step_ended("previous").is_empty());
        assert_eq!(floor.step_ended("search").contains(&Action::Hush), !playing);
        if !playing {
            let feedback = tick(&mut floor, true, now + FILL_AFTER);
            assert!(
                feedback
                    .iter()
                    .any(|action| matches!(action, Action::Fill { text } if text != line))
            );
        }
    }
}

#[test]
fn a_stream_of_short_or_overlapping_tools_cannot_postpone_feedback_forever() {
    for overlap in [false, true] {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.sent(TURN);
        let mut heard = Vec::new();
        for i in 0..=18 {
            let at = after(now, i * 100);
            if i > 0 && !overlap {
                floor.step_ended(&(i - 1).to_string());
            }
            floor.answer_step(TURN, &i.to_string(), "Reading a file.", at);
            let feedback = tick(&mut floor, true, at);
            if matches!(&feedback[..], [Action::Fill { .. }]) {
                floor.sound_started(LINE);
            }
            heard.extend(feedback);
        }
        assert!(matches!(&heard[..], [Action::Fill { .. }]));
    }
}
