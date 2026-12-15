use tokio::time::{Duration, Instant};

use super::judge::Ending;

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

#[derive(Debug, Clone, Copy)]
enum WaitingFor {
    Model,
    MoreSpeech,
    Patience(Instant),
    FinalWords(Instant),
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Quiet,
    Speaking,
    Stopped {
        settled: bool,
        waiting: WaitingFor,
        resume_by: Instant,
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
            State::Stopped {
                waiting, resume_by, ..
            } => Some(match waiting {
                WaitingFor::Model | WaitingFor::MoreSpeech => resume_by,
                WaitingFor::Patience(at) | WaitingFor::FinalWords(at) => at,
            }),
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
            settled: false,
            waiting: WaitingFor::Model,
            resume_by: now + LONG_PAUSE,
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

    pub(super) fn words(&mut self, ending: impl FnOnce() -> Ending, now: Instant) -> Option<Step> {
        if matches!(self.state, State::Quiet) {
            // A transcript can arrive even when the voice detector missed the sound.
            self.state = State::Stopped {
                settled: false,
                waiting: WaitingFor::MoreSpeech,
                resume_by: now + LONG_PAUSE,
            };
        }
        let State::Stopped {
            settled,
            waiting,
            resume_by,
        } = &mut self.state
        else {
            return None;
        };
        let ending = ending();
        match waiting {
            WaitingFor::FinalWords(_) => {
                if matches!(ending, Ending::Command | Ending::Question) || now >= *resume_by {
                    return None;
                }
                *waiting = WaitingFor::MoreSpeech;
            }
            WaitingFor::Patience(at) => {
                *at = match ending {
                    Ending::Command => now,
                    Ending::Question => (*at).min(now + self.patience),
                    Ending::Unfinished | Ending::Undecided => *resume_by + self.patience,
                };
            }
            WaitingFor::Model | WaitingFor::MoreSpeech => *resume_by = now + LONG_PAUSE,
        }
        // A revised partial can cancel the recognizer's finalization.
        // Request final words again when this longer thought ends.
        *settled = false;
        if ending == Ending::Command && matches!(waiting, WaitingFor::MoreSpeech) {
            return self.finish(now);
        }
        None
    }

    pub(super) fn judged(&mut self, finished: bool, ending: Ending, now: Instant) -> Option<Step> {
        let State::Stopped {
            waiting: waiting @ WaitingFor::Model,
            resume_by,
            ..
        } = &mut self.state
        else {
            return None;
        };
        *waiting = match ending {
            Ending::Command => return self.finish(now),
            Ending::Question if finished => {
                if self.patience.is_zero() {
                    return self.finish(now);
                }
                WaitingFor::Patience(now + self.patience)
            }
            Ending::Undecided if finished => WaitingFor::Patience(*resume_by + self.patience),
            _ => WaitingFor::MoreSpeech,
        };
        None
    }

    fn finish(&mut self, now: Instant) -> Option<Step> {
        let State::Stopped {
            settled, waiting, ..
        } = &mut self.state
        else {
            return None;
        };
        if *settled {
            self.state = State::Quiet;
            return Some(Step::End);
        }
        *waiting = WaitingFor::FinalWords(now + FINAL_WORDS);
        Some(Step::Finish { last: true })
    }

    pub(super) fn final_words(&mut self) -> Option<Step> {
        let State::Stopped {
            settled, waiting, ..
        } = &mut self.state
        else {
            return None;
        };
        if matches!(waiting, WaitingFor::FinalWords(_)) {
            self.state = State::Quiet;
            return Some(Step::End);
        }
        *settled = true;
        None
    }

    pub(super) fn tick(&mut self, now: Instant) -> Option<Step> {
        if now < self.due()? {
            return None;
        }
        if matches!(
            self.state,
            State::Stopped {
                waiting: WaitingFor::FinalWords(_),
                ..
            }
        ) {
            self.state = State::Quiet;
            return Some(Step::End);
        }
        self.finish(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::talk::judge::ending;

    #[test]
    fn final_words_can_reopen_a_thought_after_the_model_finished_it() {
        let now = Instant::now();
        for words in ["Open the browser and", "Open the browser,"] {
            let mut pause = Pause::default();
            pause.voice(true, now);
            pause.voice(false, now);
            let partial = ending("Can you open the browser?");
            pause.words(|| partial, now);
            assert_eq!(
                pause.judged(true, partial, now),
                Some(Step::Finish { last: true })
            );
            let remaining = now + LONG_PAUSE;
            pause.words(|| ending(words), now + FINAL_WORDS / 2);
            assert_eq!(pause.final_words(), None);
            assert_eq!(pause.tick(now + FINAL_WORDS), None);
            assert_eq!(pause.tick(remaining), Some(Step::End));
            assert_eq!(pause.tick(remaining), None);
        }
    }

    #[test]
    fn a_reopened_partial_requests_the_new_final_words_before_ending() {
        let now = Instant::now();
        let mut pause = Pause::default();
        pause.voice(true, now);
        pause.voice(false, now);
        assert_eq!(
            pause.judged(true, Ending::Command, now),
            Some(Step::Finish { last: true })
        );
        pause.words(|| Ending::Unfinished, now + FINAL_WORDS / 2);
        assert_eq!(pause.tick(now + FINAL_WORDS), None);
        assert_eq!(
            pause.words(|| Ending::Command, now + FINAL_WORDS),
            Some(Step::Finish { last: true })
        );
        assert_eq!(pause.final_words(), Some(Step::End));
        assert_eq!(pause.tick(now + LONG_PAUSE), None);
    }

    #[test]
    fn final_words_do_not_add_another_pause_when_the_speaker_already_waited() {
        let mut pause = Pause::default();
        let now = Instant::now();
        pause.voice(true, now);
        pause.voice(false, now);
        let unfinished = ending("Show me the browser and");
        pause.words(|| unfinished, now);
        assert_eq!(pause.judged(true, unfinished, now), None);
        let fallback = now + LONG_PAUSE;
        assert_eq!(pause.tick(fallback), Some(Step::Finish { last: true }));
        pause.words(|| unfinished, fallback);
        assert_eq!(pause.final_words(), Some(Step::End));
        assert_eq!(pause.final_words(), None);
    }

    #[test]
    fn settled_words_wait_for_the_thought_and_resuming_cancels_the_old_deadline() {
        for settled_first in [true, false] {
            let mut pause = Pause::default();
            let now = Instant::now();
            pause.voice(true, now);
            pause.voice(false, now);
            if settled_first {
                assert_eq!(pause.final_words(), None);
            }
            assert_eq!(pause.judged(false, Ending::Undecided, now), None);
            if !settled_first {
                assert_eq!(pause.final_words(), None);
            }
            let resumed = now + LONG_PAUSE * 3 / 4;
            assert_eq!(pause.tick(resumed), None);
            pause.voice(true, resumed);
            let later = resumed + LONG_PAUSE / 2;
            assert_eq!(pause.tick(later), None);
            pause.voice(false, later);
            assert_eq!(pause.final_words(), None);
            assert_eq!(pause.judged(true, Ending::Question, later), Some(Step::End));
            assert!(pause.due().is_none());
        }
    }
}
