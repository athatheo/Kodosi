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
            assert_eq!(pause.judged(false, false, now), None);
            if !settled_first {
                assert_eq!(pause.final_words(), None);
            }
            let resumed = now + Duration::from_millis(1500);
            assert_eq!(pause.tick(resumed), None);
            pause.voice(true, resumed);
            let later = resumed + Duration::from_secs(1);
            assert_eq!(pause.tick(later), None);
            pause.voice(false, later);
            assert_eq!(pause.final_words(), None);
            assert_eq!(pause.judged(true, false, later), Some(Step::End));
            assert!(pause.due().is_none());
        }
    }
}
