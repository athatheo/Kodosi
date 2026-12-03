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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_tries_often_for_a_minute_to_reach_a_computer_that_does_not_answer() {
        let now = Instant::now();
        let after = |seconds| now + Duration::from_secs(seconds);
        let mut reach = Reach::default();
        assert!(!reach.follow(true, now));
        assert_eq!(reach.due(), None);

        assert!(!reach.follow(false, after(1)), "an answer needs a moment");
        assert_eq!(reach.due(), Some(after(4)));
        assert!(reach.follow(false, after(4)));
        assert!(!reach.follow(false, after(5)));
        assert!(reach.follow(false, after(7)));
        assert_eq!(reach.lost_since(), Some(after(1)));

        assert!(
            !reach.follow(false, after(70)),
            "the device tries as when nobody waits"
        );
        assert_eq!(reach.due(), None);
        assert!(!reach.follow(true, after(80)));
        assert_eq!(reach.lost_since(), None);
    }
}
