use tokio::time::{Duration, Instant};

const AGAIN: Duration = Duration::from_secs(3);
const FOR: Duration = Duration::from_mins(1);

struct Lost {
    since: Instant,
    again: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Reach {
    lost: Option<Lost>,
}

impl Reach {
    pub(super) fn lost_since(&self) -> Option<Instant> {
        self.lost.as_ref().map(|lost| lost.since)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.lost.as_ref().and_then(|lost| lost.again)
    }

    pub(super) fn follow(&mut self, reached: bool, now: Instant) -> bool {
        if reached {
            self.lost = None;
            return false;
        }
        let lost = self.lost.get_or_insert(Lost {
            since: now,
            again: Some(now + AGAIN),
        });
        if lost.again.is_none_or(|again| now < again) {
            return false;
        }
        let end = lost.since + FOR;
        lost.again = Some(now + AGAIN).filter(|again| *again < end);
        now < end
    }
}
