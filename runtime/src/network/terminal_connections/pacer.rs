use std::time::Duration;

use tokio::time::Instant;

use crate::network::{Result, invalid};
use crate::terminal::{TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES, TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES};

const INITIAL_WINDOW: u64 = 64 * 1024;
const MINIMUM_WINDOW: u64 = 4 * 1024;
const MAXIMUM_WINDOW: u64 = 8 * 1024 * 1024;
const TRANSIT_SECONDS: f64 = 0.5;
const TYPING_SECONDS: f64 = 0.05;
const IMAGE_SECONDS: f64 = 2.0;
const SAMPLE: Duration = Duration::from_millis(200);

#[derive(Default)]
enum Sample {
    #[default]
    Idle,
    Armed,
    Running {
        started: Instant,
        bytes: u64,
    },
}

#[derive(Default)]
pub(super) struct Pacer {
    sent: u64,
    acknowledged: u64,
    bulk: u64,
    rate: f64,
    sample: Sample,
    busy: Option<(Instant, u64)>,
}

impl Pacer {
    pub(super) const fn in_transit(&self) -> u64 {
        self.sent - self.acknowledged
    }

    pub(super) fn window(&self) -> u64 {
        if self.rate == 0.0 {
            INITIAL_WINDOW
        } else {
            ((self.rate * TRANSIT_SECONDS) as u64).clamp(MINIMUM_WINDOW, MAXIMUM_WINDOW)
        }
    }

    pub(super) fn image_data_bytes(&self) -> u64 {
        ((self.rate * IMAGE_SECONDS) as u64).clamp(
            TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
            TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES,
        )
    }

    pub(super) fn project(&mut self) -> bool {
        if self.in_transit() < self.window() {
            return true;
        }
        self.blocked();
        false
    }

    pub(super) fn canvas_ready(&mut self, typing: bool, reading: bool) -> bool {
        // Two full file parts can already exceed the stall threshold on an unmeasured link.
        if !typing && (!reading || self.rate > 0.0) {
            return true;
        }
        let moment = ((self.rate * TYPING_SECONDS) as u64).clamp(MINIMUM_WINDOW, self.window());
        if self.in_transit() < moment {
            return true;
        }
        if reading {
            self.blocked();
        }
        false
    }

    pub(super) const fn blocked(&mut self) {
        if matches!(self.sample, Sample::Idle) {
            self.sample = Sample::Armed;
        }
    }

    pub(super) fn sent(&mut self, bytes: u64, now: Instant) {
        if self.in_transit() == 0 {
            self.busy = Some((now, self.acknowledged));
        }
        self.sent += bytes;
    }

    pub(super) const fn bulk(&mut self) {
        self.bulk = self.sent;
        self.blocked();
    }

    pub(super) const fn idle(&mut self) {
        if self.acknowledged >= self.bulk {
            self.sample = Sample::Idle;
        }
    }

    pub(super) fn acknowledge(&mut self, received: u64, now: Instant) -> Result<()> {
        if received < self.acknowledged || received > self.sent {
            return Err(invalid("Terminal output acknowledgement is out of range."));
        }
        let bytes = received - self.acknowledged;
        self.acknowledged = received;
        if self.in_transit() == 0
            && let Some((started, from)) = self.busy.take()
        {
            let burst = received - from;
            let elapsed = now.saturating_duration_since(started).as_secs_f64();
            if elapsed > 0.0 && (self.rate > 0.0 || burst >= INITIAL_WINDOW) {
                self.rate = self.rate.max(burst as f64 / elapsed);
            }
        }
        match self.sample {
            Sample::Idle => {}
            Sample::Armed => {
                self.sample = Sample::Running {
                    started: now,
                    bytes: 0,
                };
            }
            Sample::Running {
                started,
                bytes: total,
            } => {
                let total = total + bytes;
                let elapsed = now.saturating_duration_since(started);
                if elapsed < SAMPLE {
                    self.sample = Sample::Running {
                        started,
                        bytes: total,
                    };
                } else {
                    let measured = total as f64 / elapsed.as_secs_f64();
                    self.rate = if self.rate == 0.0 {
                        measured
                    } else {
                        f64::midpoint(self.rate, measured)
                    };
                    self.sample = Sample::Idle;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, milliseconds: u64) -> Instant {
        start + Duration::from_millis(milliseconds)
    }

    #[test]
    fn the_window_follows_the_speed_that_the_viewer_acknowledges_while_output_waits() {
        let start = Instant::now();
        let mut pacer = Pacer::default();
        assert!(pacer.project());
        pacer.sent(128 * 1024, start);
        assert!(!pacer.project());
        pacer.acknowledge(16 * 1024, at(start, 100)).unwrap();
        pacer.acknowledge(32 * 1024, at(start, 200)).unwrap();
        assert_eq!(pacer.window(), INITIAL_WINDOW);
        pacer.acknowledge(64 * 1024, at(start, 350)).unwrap();
        assert_eq!(pacer.window(), 48 * 1024 * 4 / 2);
        assert_eq!(pacer.in_transit(), 64 * 1024);
        assert!(pacer.project());

        let mut slow = Pacer::default();
        slow.sent(64 * 1024, start);
        assert!(!slow.project());
        slow.acknowledge(1024, at(start, 1000)).unwrap();
        slow.acknowledge(2048, at(start, 2000)).unwrap();
        assert_eq!(slow.window(), MINIMUM_WINDOW);
    }

    #[test]
    fn a_false_acknowledgement_is_refused() {
        let start = Instant::now();
        let mut pacer = Pacer::default();
        pacer.sent(1000, start);
        pacer.acknowledge(1000, at(start, 1000)).unwrap();
        assert!(pacer.acknowledge(1001, start).is_err());
        assert!(pacer.acknowledge(999, start).is_err());
    }
}
