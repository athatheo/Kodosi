use std::time::{Duration, Instant};

use cua_driver_core::user_activity::{Activity, Policy, Step, decide};
use desktop::{Failure, Window};
use platform_macos::{focus_arbiter::user_activity, input::skylight::front_process_matches};

use super::Input;

const POLICY: Policy = Policy {
    bound: Duration::from_secs(4),
    ..Policy::DEFAULT
};

fn decision(input: Input, front: Option<bool>, activity: Activity, waited: Duration) -> Step {
    // A window-scoped control in another app need not borrow the user's
    // pointer or focus. Menus can raise even a background window.
    if matches!(input, Input::Control) && front == Some(false) {
        return Step::Proceed;
    }
    decide(activity, waited, &POLICY)
}

fn step(window: Window, input: Input, waited: Duration) -> Step {
    let front = match (i32::try_from(window.pid), u32::try_from(window.id)) {
        (Ok(pid), Ok(id)) if matches!(input, Input::Control) => front_process_matches(pid, id),
        _ => None,
    };
    decision(input, front, user_activity(), waited)
}

pub(super) async fn defer(window: Window, input: Input) -> Result<(), Failure> {
    let started = Instant::now();
    loop {
        if cua_driver_core::input_revoked() {
            return Err(Failure::Refused);
        }
        match step(window, input, started.elapsed()) {
            Step::Proceed => return Ok(()),
            Step::GiveUp => return Err(Failure::UserBusy),
            Step::Wait => tokio::time::sleep(POLICY.poll).await,
        }
    }
}

// The user can start a gesture or switch apps during the native read.
pub(super) fn confirm(window: Window, input: Input) -> Result<(), Failure> {
    match step(window, input, POLICY.bound) {
        Step::Proceed => Ok(()),
        _ => Err(Failure::UserBusy),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_physical_drag_only_allows_known_background_controls_even_after_the_wait() {
        let drag = Activity {
            button_held: true,
            ..Activity::IDLE
        };
        for (input, front) in [
            (Input::Control, Some(true)),
            (Input::Control, None),
            (Input::Menu, Some(false)),
            (Input::Pixels, Some(false)),
        ] {
            assert_eq!(decision(input, front, drag, Duration::ZERO), Step::Wait);
            assert_eq!(decision(input, front, drag, POLICY.bound), Step::GiveUp);
            assert_eq!(
                decision(input, front, Activity::IDLE, POLICY.bound),
                Step::Proceed
            );
        }
        assert_eq!(
            decision(Input::Control, Some(false), drag, Duration::ZERO),
            Step::Proceed
        );
    }
}
