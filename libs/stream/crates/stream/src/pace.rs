use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pace {
    Acting,
    Watching,
}

impl Pace {
    pub const fn frame_rate(self) -> u32 {
        match self {
            Self::Acting => 60,
            Self::Watching => 30,
        }
    }

    pub fn frame_time(self) -> Duration {
        Duration::from_secs(1) / self.frame_rate()
    }
}

#[derive(Debug)]
pub struct Pacer {
    pace: Pace,
    acted_at: Instant,
}

impl Pacer {
    pub const HOLD: Duration = Duration::from_secs(2);

    pub const fn new(now: Instant) -> Self {
        Self {
            pace: Pace::Acting,
            acted_at: now,
        }
    }

    pub const fn pace(&self) -> Pace {
        self.pace
    }

    pub fn acted(&mut self, now: Instant) -> Option<Pace> {
        self.acted_at = self.acted_at.max(now);
        self.change(Pace::Acting)
    }

    pub fn settle(&mut self, now: Instant) -> Option<Pace> {
        if now.saturating_duration_since(self.acted_at) < Self::HOLD {
            return None;
        }
        self.change(Pace::Watching)
    }

    fn change(&mut self, pace: Pace) -> Option<Pace> {
        (std::mem::replace(&mut self.pace, pace) != pace).then_some(pace)
    }
}
