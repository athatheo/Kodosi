use std::time::Duration;

use crate::Pace;

pub(crate) const STILL: Duration = Duration::from_millis(250);
pub(crate) const PASS_EVERY: Duration = Duration::from_millis(33);
const REFINEMENTS: u32 = 60;
const LARGE_CHANGE: f64 = 1.0 / 16.0;
const CLEAN_AFTER: usize = 3;
const FIRST_REFINEMENTS: usize = 6;

#[derive(Default)]
pub(crate) struct Cleanup {
    changed: f64,
    left: u32,
}

impl Cleanup {
    pub(crate) fn drawn(&mut self, share: f64) -> bool {
        self.changed += share;
        if self.changed >= LARGE_CHANGE {
            self.changed = 0.0;
            self.left = REFINEMENTS;
        }
        self.left > 0
    }

    pub(crate) fn refined(&mut self, clean: bool) -> bool {
        self.left = if clean {
            0
        } else {
            self.left.saturating_sub(1)
        };
        self.left > 0
    }
}

#[derive(Default)]
pub(crate) struct Convergence {
    sizes: [usize; CLEAN_AFTER],
    refined: usize,
}

impl Convergence {
    pub(crate) fn refined(&mut self, bytes: usize, budget: usize) -> bool {
        self.sizes[self.refined % CLEAN_AFTER] = bytes;
        self.refined += 1;
        self.refined >= FIRST_REFINEMENTS && self.sizes.iter().all(|size| size * 3 <= budget)
    }
}

pub(crate) fn frame_budget(bitrate: u32, pace: Pace) -> usize {
    usize::try_from(bitrate / 8 / pace.frame_rate()).unwrap_or(usize::MAX)
}
