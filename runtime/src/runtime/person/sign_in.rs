//! How far the sign-in of this device is, step by step. The apps show it as it is.

use tokio::time::{Duration, Instant};
use uuid::Uuid;

use crate::runtime::Runtime;
use crate::{
    Command, Error, EventBody, Result,
    identity::storage::CredentialStore,
    network::{AccountNews, Identity, LINK_LIFE, Over, SavedSignIn, Waits},
    protocol::{AccountDeletion, AccountState, AccountStep, DeviceReset},
    text::Text,
};

/// What a person does here to sign in and to have this device trusted, and what came of it. Who is
/// signed in, and what a saved sign-in waits for, the network knows.
#[derive(Default)]
pub(in crate::runtime) struct SignIn {
    /// A command signs in or out now.
    changing: bool,
    entering: Option<Entering>,
    trusting: Option<Trusting>,
    /// Why the last try did not work.
    problem: Option<Text>,
    /// How far the last sign-in came before it failed.
    reached: u8,
    /// This device waits until it may start fresh.
    reset: Option<DeviceReset>,
    reset_due: Option<Instant>,
    /// When the oldest device that asks for approval has run out of time. The server says nothing.
    requests_due: Option<Instant>,
    deleting: Option<Deleting>,
    /// Something happened since the apps heard of it.
    news: bool,
    told: Option<AccountState>,
}

/// The sign-in that goes on.
struct Entering {
    request: String,
    step: AccountStep,
    page: Option<String>,
    code: Option<String>,
    /// The answer of the page is handed in and not taken yet: who asked, and the page to go back to if it is
    /// refused.
    handed: Option<Handed>,
}

struct Handed {
    request: String,
    page: Option<String>,
    code: Option<String>,
}

/// The way that the person picked to have this device trusted.
struct Trusting {
    request: String,
    step: AccountStep,
    /// What another device has to take, as text and for a camera.
    code: Option<(String, Vec<String>)>,
}

struct Deleting {
    request: String,
    page: Option<String>,
}

/// What the network knows of the sign-in.
struct Known {
    person: Option<Identity>,
    /// Why nobody is signed in any more.
    over: Option<Over>,
    /// Why this device is not trusted any more.
    notice: Option<Text>,
    saved: SavedSignIn,
    store: Option<CredentialStore>,
    folder: Option<String>,
}

impl SignIn {
    pub(in crate::runtime) fn begins_change(&mut self) -> Result<()> {
        if std::mem::replace(&mut self.changing, true) {
            return Err(Error::Busy);
        }
        Ok(())
    }

    pub(in crate::runtime) const fn change_ended(&mut self) {
        self.changing = false;
    }

    /// Another person is signed in now, or nobody. A sign-in that goes on does not end with that.
    pub(in crate::runtime) fn account_changed(&mut self) {
        *self = Self {
            changing: self.changing,
            entering: self.entering.take(),
            news: true,
            ..Self::default()
        };
    }

    /// The person asks for something that has steps of its own.
    pub(in crate::runtime) fn asks(&mut self, command: &Command) {
        self.news = true;
        let request = command.request_id().to_owned();
        match command {
            Command::Login { .. } => {
                (self.problem, self.reached) = (None, 0);
                self.entering = Some(Entering {
                    request,
                    step: AccountStep::Opening,
                    page: None,
                    code: None,
                    handed: None,
                });
            }
            // The step changes at once: an app whose page closes now knows that the sign-in goes on.
            Command::FinishLogin { .. } => {
                if let Some(entering) = &mut self.entering
                    && entering.step == AccountStep::Browser
                {
                    entering.step = AccountStep::Finishing;
                    entering.handed = Some(Handed {
                        request,
                        page: entering.page.take(),
                        code: entering.code.take(),
                    });
                }
            }
            Command::CancelLogin { .. } | Command::Logout { .. } => self.entering = None,
            Command::LinkDevice { code: None, .. } => self.tries(request, AccountStep::Asking),
            Command::LinkDevice { .. } => self.tries(request, AccountStep::Joining),
            Command::CancelDeviceLink { .. } => {
                (self.trusting, self.problem) = (None, None);
            }
            Command::UseRecoveryKey { .. } => self.tries(request, AccountStep::Recovering),
            Command::ResetDevices { .. } => self.tries(request, AccountStep::StartingFresh),
            Command::CancelReset { reset_id, .. } if self.waits_for(reset_id) => {
                self.tries(request, AccountStep::Waiting);
            }
            Command::DeleteAccount { .. } => {
                self.deleting = Some(Deleting {
                    request,
                    page: None,
                });
            }
            Command::CancelDeleteAccount { .. } => self.deleting = None,
            _ => {}
        }
    }

    fn tries(&mut self, request: String, step: AccountStep) {
        self.problem = None;
        self.trusting = Some(Trusting {
            request,
            step,
            code: None,
        });
    }

    fn waits_for(&self, reset: &str) -> bool {
        self.reset.as_ref().is_some_and(|own| own.reset_id == reset)
    }

    /// What the person asked for is done, or it did not work.
    pub(in crate::runtime) fn answered(&mut self, request: &str, problem: Option<Text>) {
        self.news = true;
        let entered = |entering: &mut Entering| entering.request == request;
        let tried = |trusting: &mut Trusting| {
            trusting.request == request && (problem.is_some() || !waits_for_another(trusting.step))
        };
        if let Some(entering) = self.entering.take_if(entered) {
            self.reached = parts_done(entering.step);
            self.problem = problem;
        } else if let Some(entering) = &mut self.entering
            && let Some(handed) = entering.handed.take_if(|handed| handed.request == request)
        {
            // The answer was refused: the person is still on the page and can finish or cancel.
            if problem.is_some() && entering.step == AccountStep::Finishing {
                entering.step = AccountStep::Browser;
                (entering.page, entering.code) = (handed.page, handed.code);
            }
        } else if self.trusting.take_if(tried).is_some() {
            self.problem = problem;
        }
        self.deleting
            .take_if(|deleting| deleting.request == request);
    }

    /// `trusted` says whether this device is an approved one of the person now.
    pub(in crate::runtime) fn hear(&mut self, news: AccountNews, trusted: bool) {
        self.news = true;
        match news {
            AccountNews::Changed if trusted => {
                (self.trusting, self.problem, self.reset) = (None, None, None);
            }
            AccountNews::Changed => {}
            AccountNews::Page { address, code } => {
                if let Some(entering) = &mut self.entering {
                    entering.step = AccountStep::Browser;
                    (entering.page, entering.code) = (Some(address), code);
                    entering.handed = None;
                }
            }
            AccountNews::Finishing => self.finishes(),
            AccountNews::Reset(reset) => {
                let wait = reset.as_ref().filter(|reset| !reset.ready).map(left);
                self.reset_due = wait.map(|wait| Instant::now() + wait);
                self.reset = reset;
            }
            AccountNews::LinkCode { code, qr } => {
                if let Some(trusting) = &mut self.trusting {
                    trusting.step = AccountStep::ShowingCode;
                    trusting.code = Some((code, qr));
                }
            }
            AccountNews::LinkEnded(why) => {
                let linking = |trusting: &mut Trusting| waits_for_another(trusting.step);
                if self.trusting.take_if(linking).is_some() {
                    self.problem = why;
                }
            }
            AccountNews::DeletionPage(page) => {
                if let Some(deleting) = &mut self.deleting {
                    deleting.page = Some(page);
                }
            }
        }
    }

    /// Other devices ask for approval, or none does any more.
    pub(in crate::runtime) fn hear_requests(&mut self, any: bool) {
        self.requests_due = any.then(|| {
            let due = Instant::now() + LINK_LIFE;
            self.requests_due.unwrap_or(due)
        });
    }

    pub(in crate::runtime) fn due(&self) -> Option<Instant> {
        self.reset_due.into_iter().chain(self.requests_due).min()
    }

    /// The wait for a new start can be over.
    fn wait_is_over(&mut self) -> bool {
        let due = |at: &mut Instant| *at <= Instant::now();
        self.reset_due.take_if(due).is_some()
    }

    fn finishes(&mut self) {
        if let Some(entering) = &mut self.entering {
            entering.step = AccountStep::Finishing;
            (entering.page, entering.code) = (None, None);
        }
    }

    /// The one place that says where the sign-in is.
    fn state(&self, known: Known) -> AccountState {
        let mut state = AccountState::default();
        if known.person.as_ref().is_some_and(|person| person.enrolled) {
            // What else goes on does not concern who is signed in.
            state.step = AccountStep::Ready;
        } else if let Some(entering) = &self.entering {
            state.step = entering.step;
            state.code.clone_from(&entering.code);
            let page = if entering.code.is_some() {
                &mut state.code_page
            } else {
                &mut state.page
            };
            page.clone_from(&entering.page);
        } else if let SavedSignIn::Waits(why) = known.saved {
            state.step = AccountStep::Restoring;
            state.waits_for = why;
            state.message = why.map(|why| waiting_for(why, known.store, known.folder.as_deref()));
        } else if known.person.is_none() {
            state.step = AccountStep::SignedOut;
            state.message = self.problem.clone().or_else(|| Some(known.over?.text()));
        } else if let Some(trusting) = &self.trusting {
            state.step = trusting.step;
            (state.code, state.qr) = trusting.code.clone().unzip();
        } else if self.reset.is_some() {
            state.step = AccountStep::Waiting;
            state.message.clone_from(&self.problem);
        } else {
            state.step = AccountStep::Choosing;
            state.message = self.problem.clone().or(known.notice);
        }
        state.done = if state.step == AccountStep::SignedOut {
            self.reached
        } else {
            parts_done(state.step)
        };
        if state.step == AccountStep::Waiting {
            state.reset = self.reset.clone().map(|reset| DeviceReset {
                ready: reset.ready || left(&reset).is_zero(),
                ..reset
            });
        }
        if known.person.is_some() || state.step == AccountStep::Restoring {
            (state.credential_store, state.credential_folder) = (known.store, known.folder);
        }
        if let Some(person) = known.person {
            state.display_name = Some(person.display_name);
            state.device_id = Some(person.device_id);
        }
        state.deletion = self.deleting.as_ref().map(|deleting| AccountDeletion {
            page: deleting.page.clone(),
        });
        state
    }
}

/// How long a device still waits before it may start fresh.
fn left(reset: &DeviceReset) -> Duration {
    let now = crate::clock::now_signed_ms();
    let left = reset.ready_at_ms.saturating_sub(now);
    Duration::from_millis(u64::try_from(left).unwrap_or_default())
}

/// How many of the three parts are done: the page, the sign-in on it, and the trust in this device.
const fn parts_done(step: AccountStep) -> u8 {
    match step {
        AccountStep::Restoring | AccountStep::SignedOut | AccountStep::Opening => 0,
        AccountStep::Browser => 1,
        AccountStep::Ready => 3,
        _ => 2,
    }
}

const fn waits_for_another(step: AccountStep) -> bool {
    matches!(step, AccountStep::ShowingCode | AccountStep::Joining)
}

fn waiting_for(why: Waits, store: Option<CredentialStore>, folder: Option<&str>) -> Text {
    let phone = cfg!(feature = "phone");
    match (why, store, folder) {
        (Waits::Offline, ..) => text!("Kodosi signs you in when it reaches the server."),
        (Waits::Server, ..) => text!("The Kodosi server does not answer. Kodosi tries again."),
        (Waits::Update, ..) => text!("Update Kodosi to sign in."),
        (Waits::Keys, Some(CredentialStore::Keychain), _) if cfg!(target_os = "linux") => {
            text!("Unlock the keychain. Kodosi tries again.")
        }
        // Android keeps the keys in a store that has no name for a person.
        (Waits::Keys, Some(CredentialStore::Keychain), _) if !cfg!(target_os = "android") => text!(
            "Kodosi cannot open the Keychain, where it keeps your sign-in. Kodosi tries again."
        ),
        (Waits::Keys, _, Some(folder)) if !phone => {
            text!(
                "Kodosi cannot read your sign-in in {folder}.",
                folder = folder
            )
        }
        (Waits::Keys, ..) => text!("Kodosi could not read your saved sign-in."),
    }
}

impl Runtime {
    /// Whether what the network knows is about the account that the runtime works with.
    fn knows_the_account(&self) -> bool {
        self.scope.network_generation == self.network.generation()
            && self.scope.user == self.network.identity().map(|person| person.user_id)
    }

    pub(in crate::runtime) fn account_state(&self) -> AccountState {
        let (store, folder) = self.network.credential_place();
        let mut state = self.sign_in.state(Known {
            person: self.network.identity(),
            over: self.network.ended().map(|ended| ended.over),
            notice: self.network.notice(),
            saved: self.network.saved_sign_in(),
            store,
            folder,
        });
        if state.step == AccountStep::Ready {
            state.report_server = Some(self.network.report_server());
        }
        state
    }

    /// Tells the apps when it changed.
    pub(in crate::runtime) fn tell_account(&mut self) {
        self.sign_in.news |= self.sign_in.wait_is_over();
        if !self.sign_in.news || !self.knows_the_account() {
            return;
        }
        self.sign_in.news = false;
        let state = self.account_state();
        if self.sign_in.told.as_ref() != Some(&state) {
            self.sign_in.told = Some(state.clone());
            self.emit(EventBody::Account { state });
        }
    }

    pub(in crate::runtime) fn tend_requests(&mut self) {
        let due = |at: &mut Instant| *at <= Instant::now();
        if self.sign_in.requests_due.take_if(due).is_some() {
            self.refresh(Command::RefreshDevices {
                request_id: Uuid::now_v7().to_string(),
            });
        }
    }

    pub(in crate::runtime) fn is_trusted(&self) -> bool {
        self.network.identity().is_some_and(|own| own.enrolled)
    }

    /// The name that others see of the person.
    pub(in crate::runtime) fn person_name(&self) -> Option<String> {
        self.network.identity().map(|person| person.display_name)
    }

    pub(in crate::runtime) fn shown_name(&self) -> String {
        self.person_name().unwrap_or_else(|| "Someone".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn asks(sign_in: &mut SignIn, kind: &str, request: &str, mut fields: Value) {
        fields["type"] = json!(kind);
        fields["requestId"] = json!(request);
        sign_in.asks(&serde_json::from_value(fields).unwrap());
    }

    /// Where the sign-in is, for nobody or for a person whose device is not trusted yet.
    fn seen(sign_in: &SignIn, signed_in: bool) -> (AccountStep, Option<String>, u8) {
        let person = signed_in.then(|| Identity {
            user_id: "owner".to_owned(),
            device_id: "this-device".to_owned(),
            display_name: "You".to_owned(),
            enrolled: false,
        });
        let state = sign_in.state(Known {
            person,
            over: None,
            notice: None,
            saved: SavedSignIn::Settled,
            store: None,
            folder: None,
        });
        let said = state.message.map(|message| message.to_string());
        (state.step, said, state.done)
    }

    #[test]
    fn a_refused_last_step_leaves_the_sign_in_on_its_page() {
        let mut sign_in = SignIn::default();
        let step = |sign_in: &SignIn| seen(sign_in, false).0;
        asks(&mut sign_in, "auth.login.start", "a", json!({}));
        let page = AccountNews::Page {
            address: "https://sign-in.test/".to_owned(),
            code: None,
        };
        sign_in.hear(page, false);
        let answer = json!({"url":"com.kodosi:/auth?code=other"});
        asks(&mut sign_in, "auth.login.finish", "b", answer);
        assert_eq!(
            step(&sign_in),
            AccountStep::Finishing,
            "a page that closes now does not end the sign-in"
        );
        let refusal = Text::plain("This answer does not belong to the sign-in.");
        sign_in.answered("b", Some(refusal));
        assert_eq!(
            step(&sign_in),
            AccountStep::Browser,
            "the person can still finish or cancel"
        );
        sign_in.hear(AccountNews::Finishing, false);
        assert_eq!(step(&sign_in), AccountStep::Finishing);
    }

    #[test]
    fn a_device_that_stops_its_new_start_can_pick_a_way_again_and_a_late_answer_changes_nothing() {
        let mut sign_in = SignIn::default();
        let step = |sign_in: &SignIn| seen(sign_in, true).0;
        let reset = "11111111-1111-4111-8111-111111111111";
        asks(&mut sign_in, "devices.reset", "a", json!({}));
        assert_eq!(step(&sign_in), AccountStep::StartingFresh);
        let waits = DeviceReset {
            reset_id: reset.to_owned(),
            device_label: "Phone".to_owned(),
            ready_at_ms: i64::MAX,
            ready: false,
        };
        sign_in.hear(AccountNews::Reset(Some(waits)), false);
        sign_in.answered("a", None);
        assert_eq!(step(&sign_in), AccountStep::Waiting);
        asks(
            &mut sign_in,
            "devices.reset.cancel",
            "b",
            json!({"resetId":reset}),
        );
        sign_in.hear(AccountNews::Reset(None), false);
        sign_in.answered("b", None);
        assert_eq!(step(&sign_in), AccountStep::Choosing);

        let code = || AccountNews::LinkCode {
            code: "CODE".to_owned(),
            qr: Vec::new(),
        };
        asks(&mut sign_in, "devices.link.startSelf", "c", json!({}));
        asks(&mut sign_in, "devices.link.cancelSelf", "d", json!({}));
        sign_in.hear(code(), false);
        sign_in.answered("c", None);
        assert_eq!(step(&sign_in), AccountStep::Choosing);
        asks(&mut sign_in, "devices.link.startSelf", "e", json!({}));
        sign_in.hear(code(), false);
        sign_in.answered("e", None);
        assert_eq!(step(&sign_in), AccountStep::ShowingCode);
        sign_in.hear(AccountNews::LinkEnded(Some(Text::plain("Refused"))), false);
        let refused = (AccountStep::Choosing, Some("Refused".to_owned()), 2);
        assert_eq!(seen(&sign_in, true), refused);
    }

    #[test]
    fn a_sign_in_that_fails_says_why_in_its_place_and_one_that_the_person_left_says_nothing() {
        let mut sign_in = SignIn::default();
        let out = |why: Option<&str>, done| (AccountStep::SignedOut, why.map(str::to_owned), done);
        asks(&mut sign_in, "auth.login.start", "a", json!({}));
        assert_eq!(seen(&sign_in, false).0, AccountStep::Opening);
        asks(&mut sign_in, "auth.login.cancel", "b", json!({}));
        sign_in.answered("a", Some(Text::plain("Cancelled")));
        assert_eq!(seen(&sign_in, false), out(None, 0));

        asks(&mut sign_in, "auth.login.start", "c", json!({}));
        let page = AccountNews::Page {
            address: "https://example.com".to_owned(),
            code: None,
        };
        sign_in.hear(page, false);
        assert_eq!(seen(&sign_in, false).0, AccountStep::Browser);
        sign_in.answered("c", Some(Text::plain("Offline")));
        assert_eq!(seen(&sign_in, false), out(Some("Offline"), 1));
    }
}
