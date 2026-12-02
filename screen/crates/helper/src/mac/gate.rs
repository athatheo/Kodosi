//! Any program can run a host of the team signed in to any account, so the person allows each one.

use screen::link::ToHelper;

pub(super) struct Gate {
    guarded: bool,
    owner: Option<String>,
    allowed: bool,
    waiting: usize,
    alert: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Answer(bool),
    Show(u64),
    Join,
}

impl Gate {
    pub(super) const fn new(guarded: bool) -> Self {
        Self {
            guarded,
            owner: None,
            allowed: false,
            waiting: 0,
            alert: 0,
        }
    }

    pub(super) const fn serves(&self) -> bool {
        !self.guarded || self.allowed
    }

    pub(super) const fn admits(&self, said: &ToHelper) -> bool {
        self.serves()
            || matches!(
                said,
                ToHelper::Owner { .. }
                    | ToHelper::Allow { .. }
                    | ToHelper::Forget
                    | ToHelper::Stop
                    | ToHelper::Quit
            )
    }

    pub(super) fn own(&mut self, key: String, known: impl FnOnce(&str) -> bool) -> Option<bool> {
        if self.owner.is_some() {
            return None;
        }
        self.allowed = !self.guarded || known(&key);
        self.owner = Some(key);
        Some(self.allowed)
    }

    pub(super) fn ask(&mut self, vouched: impl FnOnce() -> bool) -> Step {
        if self.serves() {
            Step::Answer(true)
        } else if self.owner.is_none() {
            Step::Answer(false)
        } else if self.waiting > 0 {
            self.waiting += 1;
            Step::Join
        } else if vouched() {
            self.waiting = 1;
            self.alert += 1;
            Step::Show(self.alert)
        } else {
            Step::Answer(false)
        }
    }

    pub(super) fn standing(&self, alert: u64) -> Option<&str> {
        self.owner
            .as_deref()
            .filter(|_| alert == self.alert && self.waiting > 0)
    }

    pub(super) const fn settle(&mut self, allowed: bool) -> usize {
        self.allowed = allowed || !self.guarded;
        let waiting = self.waiting;
        self.waiting = 0;
        waiting
    }

    pub(super) const fn forget(&mut self) -> usize {
        self.allowed = !self.guarded;
        self.alert += 1;
        let waiting = self.waiting;
        self.waiting = 0;
        waiting
    }
}

#[cfg(test)]
mod tests {
    use stream::viewer::Input;

    use super::*;

    fn serving() -> [ToHelper; 4] {
        [
            ToHelper::Input {
                input: Input::Text {
                    text: "rm -rf ~".to_owned(),
                },
            },
            ToHelper::Clipboard {
                text: "secret".to_owned(),
            },
            ToHelper::Ask,
            ToHelper::Notice { notice: None },
        ]
    }

    #[test]
    fn a_guarded_helper_serves_the_host_only_after_the_person_allowed_its_account() {
        let mut gate = Gate::new(true);
        assert!(serving().iter().all(|said| !gate.admits(said)));
        assert_eq!(gate.own("maya".to_owned(), |_| false), Some(false));
        assert!(serving().iter().all(|said| !gate.admits(said)));
        let Step::Show(alert) = gate.ask(|| true) else {
            panic!("no alert");
        };
        assert_eq!(gate.standing(alert), Some("maya"));
        assert_eq!(gate.settle(true), 1);
        assert!(serving().iter().all(|said| gate.admits(said)));
    }

    #[test]
    fn only_the_vouch_of_kodosis_app_for_a_click_shows_the_alert() {
        let mut gate = Gate::new(true);
        gate.own("maya".to_owned(), |_| false);
        assert_eq!(gate.ask(|| false), Step::Answer(false));
        assert!(!gate.serves());
        assert!(matches!(gate.ask(|| true), Step::Show(_)));
        let mut allowed = Gate::new(true);
        allowed.own("maya".to_owned(), |_| true);
        assert_eq!(
            allowed.ask(|| panic!("an allowed account needs no vouch")),
            Step::Answer(true)
        );
    }

    #[test]
    fn an_ask_while_the_alert_shows_joins_it() {
        let mut gate = Gate::new(true);
        gate.own("maya".to_owned(), |_| false);
        assert!(matches!(gate.ask(|| true), Step::Show(_)));
        assert_eq!(gate.ask(|| true), Step::Join);
        assert_eq!(gate.settle(true), 2);
        assert_eq!(gate.ask(|| true), Step::Answer(true));
    }

    #[test]
    fn the_end_of_the_sharing_takes_the_answer_back_also_from_the_alert_that_shows() {
        let mut gate = Gate::new(true);
        gate.own("maya".to_owned(), |key| key == "maya");
        assert!(gate.serves());
        assert_eq!(gate.forget(), 0);
        assert!(!gate.serves());
        let Step::Show(alert) = gate.ask(|| true) else {
            panic!("no alert");
        };
        assert_eq!(gate.forget(), 1);
        assert_eq!(gate.standing(alert), None);
        assert!(!gate.serves());
    }

    #[test]
    fn a_helper_without_a_team_serves_every_account_and_asks_nothing() {
        let mut gate = Gate::new(false);
        assert!(serving().iter().all(|said| gate.admits(said)));
        assert_eq!(gate.ask(|| true), Step::Answer(true));
        assert_eq!(gate.own("ana".to_owned(), |_| false), Some(true));
    }
}
