use tokio::time::{Duration, Instant};

/// In 39 minutes of recorded speech, people went on after a longer silence once.
const LONG_PAUSE: Duration = Duration::from_secs(2);
const FINAL_WORDS: Duration = Duration::from_millis(400);
/// A person who went on after the talk took a pause for the end of their thought pauses like that
/// again, so their next pauses get more time.
const MORE_PATIENCE: Duration = Duration::from_millis(400);
const MOST_PATIENCE: Duration = Duration::from_millis(1_200);
const WENT_ON_WITHIN: Duration = Duration::from_secs(3);
const CALM_ENDS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// Android's recognizer ends its session to settle words, and loses words that come just after
    /// the next session starts.
    Finish {
        last: bool,
    },
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Quiet,
    Speaking,
    Stopped {
        asked: bool,
        settled: bool,
        finished: bool,
        judged: bool,
        held: bool,
        until: Instant,
    },
}

#[derive(Debug, Default)]
pub(super) struct Pause {
    state: State,
    patience: Duration,
    sent_at: Option<Instant>,
    went_on: bool,
    calm: u8,
}

impl Pause {
    pub(super) const fn due(&self) -> Option<Instant> {
        match self.state {
            State::Stopped { until, .. } => Some(until),
            State::Quiet | State::Speaking => None,
        }
    }

    pub(super) fn voice(&mut self, speaks: bool, now: Instant) -> Option<Step> {
        if speaks {
            self.went_on |= self
                .sent_at
                .is_some_and(|at| now.duration_since(at) < WENT_ON_WITHIN);
            self.state = State::Speaking;
            return None;
        }
        self.state = State::Stopped {
            asked: false,
            settled: false,
            finished: false,
            judged: false,
            held: false,
            until: now + LONG_PAUSE,
        };
        Some(Step::Finish { last: false })
    }

    pub(super) fn sent(&mut self, continues: bool, now: Instant) {
        if std::mem::take(&mut self.went_on) && continues {
            self.patience = (self.patience + MORE_PATIENCE).min(MOST_PATIENCE);
            self.calm = 0;
        } else {
            self.calm += 1;
            if self.calm == CALM_ENDS {
                self.calm = 0;
                self.patience = self.patience.saturating_sub(MORE_PATIENCE);
            }
        }
        self.sent_at = Some(now);
    }

    pub(super) fn words(&mut self, whole: bool, now: Instant) -> Option<Step> {
        match &mut self.state {
            State::Quiet => {
                self.state = State::Stopped {
                    asked: false,
                    settled: false,
                    finished: false,
                    judged: true,
                    held: false,
                    until: now + LONG_PAUSE,
                };
            }
            State::Stopped {
                asked,
                settled,
                finished: false,
                until,
                ..
            } => {
                // Words that go to Dosi unsettled come again later, for the same part of the sound.
                if *settled {
                    *asked = false;
                }
                *settled = false;
                *until = now + LONG_PAUSE;
            }
            State::Speaking | State::Stopped { .. } => return None,
        }
        whole.then(|| self.finish(Duration::ZERO, now)).flatten()
    }

    /// `whole` words are a command to the talk, which waits for nothing more.
    pub(super) fn judged(&mut self, finished: bool, whole: bool, now: Instant) -> Option<Step> {
        if let State::Stopped { judged, .. } = &mut self.state {
            *judged = true;
        }
        let patience = if whole { Duration::ZERO } else { self.patience };
        (finished || whole)
            .then(|| self.finish(patience, now))
            .flatten()
    }

    fn finish(&mut self, patience: Duration, now: Instant) -> Option<Step> {
        let State::Stopped {
            asked,
            settled,
            finished: finished @ false,
            judged: true,
            held,
            until,
        } = &mut self.state
        else {
            return None;
        };
        if !patience.is_zero() {
            // Android's recognizer is asked for its last words only after this time, as that ends
            // its session.
            *finished = true;
            *held = true;
            *until = now + patience;
            return None;
        }
        if *settled {
            self.state = State::Quiet;
            return Some(Step::End);
        }
        *finished = true;
        *until = now + FINAL_WORDS;
        (!std::mem::replace(asked, true)).then_some(Step::Finish { last: true })
    }

    pub(super) fn final_words(&mut self) -> Option<Step> {
        let State::Stopped {
            settled,
            finished,
            held,
            ..
        } = &mut self.state
        else {
            return None;
        };
        *settled = true;
        if !*finished || *held {
            return None;
        }
        self.state = State::Quiet;
        Some(Step::End)
    }

    pub(super) fn tick(&mut self, now: Instant) -> Option<Step> {
        let State::Stopped {
            asked,
            settled,
            finished,
            held,
            until,
            ..
        } = &mut self.state
        else {
            return None;
        };
        if now < *until {
            return None;
        }
        *held = false;
        if *asked || *settled {
            self.state = State::Quiet;
            return Some(Step::End);
        }
        *asked = true;
        *finished = true;
        *until = now + FINAL_WORDS;
        Some(Step::Finish { last: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(now: Instant, milliseconds: u64) -> Instant {
        now + Duration::from_millis(milliseconds)
    }

    const SETTLE: Option<Step> = Some(Step::Finish { last: false });
    const LAST_WORDS: Option<Step> = Some(Step::Finish { last: true });
    const END: Option<Step> = Some(Step::End);

    #[test]
    fn a_finished_thought_ends_when_the_voice_stayed_quiet_and_the_final_words_came() {
        let mut pause = Pause::default();
        let now = Instant::now();
        assert_eq!(pause.voice(true, now), None);
        assert_eq!(
            pause.judged(true, false, now),
            None,
            "the person still speaks"
        );
        assert_eq!(pause.voice(false, after(now, 900)), SETTLE);
        pause.words(false, after(now, 1_000));
        assert_eq!(
            pause.final_words(),
            None,
            "the turn model did not judge yet"
        );
        assert_eq!(pause.judged(true, false, after(now, 1_400)), END);
        assert_eq!(pause.due(), None);
    }

    #[test]
    fn a_recognizer_that_did_not_settle_at_the_voices_stop_is_asked_for_the_last_words() {
        let mut pause = Pause::default();
        let now = Instant::now();
        pause.voice(true, now);
        assert_eq!(pause.voice(false, after(now, 1_000)), SETTLE);
        pause.words(false, after(now, 1_100));
        assert_eq!(pause.judged(true, false, after(now, 1_500)), LAST_WORDS);
        assert_eq!(pause.final_words(), END);

        pause.voice(true, after(now, 3_000));
        pause.voice(false, after(now, 4_000));
        assert_eq!(pause.judged(true, false, after(now, 4_500)), LAST_WORDS);
        assert_eq!(pause.tick(after(now, 4_800)), None);
        assert_eq!(
            pause.tick(after(now, 4_900)),
            END,
            "the recognizer did not answer"
        );
    }

    #[test]
    fn a_voice_that_goes_on_after_a_short_stop_ends_nothing() {
        let mut pause = Pause::default();
        let now = Instant::now();
        pause.voice(true, now);
        assert_eq!(pause.voice(false, after(now, 900)), SETTLE);
        assert_eq!(pause.final_words(), None);
        pause.voice(true, after(now, 1_300));
        assert_eq!(pause.judged(true, false, after(now, 1_350)), None);
        assert_eq!(pause.tick(after(now, 9_000)), None);
    }

    #[test]
    fn an_unfinished_thought_waits_for_more_words_and_ends_after_a_long_pause() {
        let mut pause = Pause::default();
        let now = Instant::now();
        pause.voice(true, now);
        pause.voice(false, after(now, 900));
        assert_eq!(pause.judged(false, false, after(now, 1_400)), None);
        assert_eq!(pause.final_words(), None);
        pause.voice(true, after(now, 2_000));
        assert_eq!(pause.tick(after(now, 3_500)), None, "the person went on");

        pause.voice(false, after(now, 5_000));
        pause.final_words();
        assert_eq!(pause.judged(false, false, after(now, 5_500)), None);
        assert_eq!(pause.tick(after(now, 6_900)), None);
        assert_eq!(pause.tick(after(now, 7_000)), END);

        pause.voice(true, after(now, 10_000));
        pause.voice(false, after(now, 11_000));
        pause.judged(false, false, after(now, 11_500));
        assert_eq!(pause.tick(after(now, 13_000)), LAST_WORDS);
        assert_eq!(pause.final_words(), END);
    }

    #[test]
    fn words_after_the_recognizer_settled_get_settled_too_before_the_persons_words_end() {
        let mut pause = Pause::default();
        let now = Instant::now();
        pause.voice(true, now);
        assert_eq!(pause.voice(false, after(now, 900)), SETTLE);
        pause.words(false, after(now, 950));
        assert_eq!(pause.final_words(), None);
        assert_eq!(pause.judged(false, false, after(now, 1_400)), None);

        pause.words(false, after(now, 2_000));
        assert_eq!(pause.tick(after(now, 3_900)), None);
        assert_eq!(
            pause.tick(after(now, 4_000)),
            LAST_WORDS,
            "the voice detector did not hear that the person went on"
        );
        assert_eq!(pause.final_words(), END);
    }

    #[test]
    fn words_that_the_voice_detector_did_not_hear_end_after_a_long_pause_too() {
        let mut pause = Pause::default();
        let now = Instant::now();
        pause.words(false, now);
        pause.words(false, after(now, 1_000));
        assert_eq!(pause.tick(after(now, 2_900)), None, "words still came");
        assert_eq!(pause.tick(after(now, 3_000)), LAST_WORDS);
        assert_eq!(pause.final_words(), END);
    }

    #[test]
    fn a_command_to_the_talk_ends_when_the_voice_stayed_quiet_however_it_sounds() {
        let mut pause = Pause::default();
        let now = Instant::now();
        pause.voice(true, now);
        assert_eq!(pause.voice(false, after(now, 600)), SETTLE);
        assert_eq!(
            pause.words(true, after(now, 800)),
            None,
            "the person is possibly between two words"
        );
        assert_eq!(pause.final_words(), None);
        assert_eq!(pause.judged(false, true, after(now, 1_100)), END);

        pause.voice(true, after(now, 5_000));
        pause.voice(false, after(now, 5_600));
        assert_eq!(pause.words(false, after(now, 5_700)), None);
        assert_eq!(pause.judged(false, false, after(now, 6_100)), None);
        assert_eq!(pause.words(true, after(now, 6_200)), LAST_WORDS);
        assert_eq!(pause.final_words(), END);
    }

    fn turn(pause: &mut Pause, from: Instant) -> Option<Step> {
        pause.voice(true, from);
        assert_eq!(pause.voice(false, after(from, 1_000)), SETTLE);
        assert_eq!(pause.final_words(), None);
        pause.judged(true, false, after(from, 1_700))
    }

    #[test]
    fn a_person_who_went_on_after_an_early_end_gets_more_time_for_their_next_pauses() {
        let mut pause = Pause::default();
        let now = Instant::now();
        assert_eq!(turn(&mut pause, now), END);
        pause.sent(false, after(now, 1_700));

        assert_eq!(
            turn(&mut pause, after(now, 2_700)),
            END,
            "one early end is not known before the words that follow it went"
        );
        pause.sent(true, after(now, 4_400));

        let third = after(now, 20_000);
        assert_eq!(turn(&mut pause, third), None, "the talk waits longer now");
        assert_eq!(pause.final_words(), None);
        assert_eq!(pause.tick(after(third, 2_000)), None);
        assert_eq!(pause.tick(after(third, 2_100)), END);
        pause.sent(false, after(third, 2_100));

        let fourth = after(now, 40_000);
        assert_eq!(turn(&mut pause, fourth), None);
        pause.voice(true, after(fourth, 1_900));
        assert_eq!(
            pause.tick(after(fourth, 9_000)),
            None,
            "a person who goes on in that time is not cut"
        );
    }

    #[test]
    fn a_command_to_the_talk_and_words_long_after_a_message_wait_no_longer() {
        let mut pause = Pause::default();
        let now = Instant::now();
        assert_eq!(turn(&mut pause, now), END);
        pause.sent(false, after(now, 1_700));
        assert_eq!(turn(&mut pause, after(now, 9_000)), END);
        pause.sent(true, after(now, 10_700));
        assert_eq!(
            turn(&mut pause, after(now, 30_000)),
            END,
            "words that come long after a message are a new thought"
        );
        pause.sent(false, after(now, 31_700));

        assert_eq!(turn(&mut pause, after(now, 32_000)), END);
        pause.sent(true, after(now, 33_700));
        let command = after(now, 50_000);
        pause.voice(true, command);
        pause.voice(false, after(command, 600));
        pause.final_words();
        assert_eq!(pause.judged(false, true, after(command, 1_300)), END);
    }

    #[test]
    fn the_extra_time_goes_away_when_the_person_stops_to_pause() {
        let mut pause = Pause::default();
        let now = Instant::now();
        assert_eq!(turn(&mut pause, now), END);
        pause.sent(false, after(now, 1_700));
        assert_eq!(turn(&mut pause, after(now, 2_000)), END);
        pause.sent(true, after(now, 3_700));
        for number in 1..=8 {
            let from = after(now, number * 20_000);
            assert_eq!(turn(&mut pause, from), None);
            assert_eq!(pause.tick(after(from, 2_100)), END);
            pause.sent(false, after(from, 2_100));
        }
        assert_eq!(turn(&mut pause, after(now, 200_000)), END);
    }
}
