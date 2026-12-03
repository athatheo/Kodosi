use tokio::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Times {
    pub heard: Duration,
    pub answer: Duration,
    pub voice: Duration,
}

struct Turn {
    heard: Duration,
    sent: Instant,
    said: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Clock {
    quiet: Option<Instant>,
    turn: Option<Turn>,
}

impl Clock {
    pub(super) fn quiet(&mut self, after: Duration, now: Instant) {
        self.quiet = now.checked_sub(after);
    }

    pub(super) fn sent(&mut self, now: Instant) {
        self.turn = self.quiet.take().map(|quiet| Turn {
            heard: now.saturating_duration_since(quiet),
            sent: now,
            said: None,
        });
    }

    pub(super) fn said(&mut self, now: Instant) {
        if let Some(turn) = self.turn.as_mut() {
            turn.said.get_or_insert(now);
        }
    }

    pub(super) fn sounded(&mut self, now: Instant) -> Option<Times> {
        let said = self.turn.as_ref()?.said?;
        let turn = self.turn.take()?;
        Some(Times {
            heard: turn.heard,
            answer: said.saturating_duration_since(turn.sent),
            voice: now.saturating_duration_since(said),
        })
    }
}
