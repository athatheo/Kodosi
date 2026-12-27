//! The questions that wait for the owner's OK in the app.

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    super::Runtime,
    Held, Origin,
    gates::{Question, trusting},
    shown,
};
use crate::{
    Command, Error, Event, EventBody, Result,
    ids::{parse_id, short_id},
    network,
    protocol::{APPROVAL_READ, APPROVAL_WAIT, ApprovalOutcome, answer_time},
    text::Text,
};

pub(super) const MOST_APPROVALS: usize = 8;

pub(super) fn others_first() -> Text {
    text!("Other requests wait for your OK in the Kodosi app. Answer them first.")
}

enum Asked {
    Command(Box<Held>),
    SignIn(network::SignIn),
}

impl Asked {
    fn gone(&self) -> bool {
        match self {
            Self::Command(held) => held.asker.is_gone(),
            Self::SignIn(sign_in) => sign_in.reply.is_closed(),
        }
    }

    fn end(self, runtime: &mut Runtime, why: &Error) {
        match self {
            Self::Command(held) => runtime.error(&held.command, why),
            Self::SignIn(sign_in) => drop(sign_in.reply.send(Err(match why {
                Error::Stale => network::Error::Stale,
                Error::NotAllowed(text) => network::Error::NotAllowed(text.clone()),
                why => network::Error::Text(why.text()),
            }))),
        }
    }
}

pub(super) struct Approval {
    asked: Asked,
    question: EventBody,
    pub(super) until: Instant,
}

impl Runtime {
    pub(super) fn ask_about(&mut self, held: Held, question: &Question) -> Result<()> {
        self.can_ask()?;
        let operation = held.command.operation();
        let request = held.command.request_id().to_owned();
        let origin = held.asker.origin;
        let until = self.ask_owner(
            Asked::Command(Box::new(held)),
            question,
            origin,
            operation,
            &request,
        );
        self.sharing
            .lane
            .hold(&request, until + answer_time(operation));
        Ok(())
    }

    fn can_ask(&self) -> Result<()> {
        if self.clients.apps().next().is_none() {
            return Err(Error::Refused(text!(
                "Open Kodosi on this computer to approve, or start the action in Kodosi on another of your devices."
            )));
        }
        if self.sharing.approvals.len() >= MOST_APPROVALS {
            return Err(Error::Refused(others_first()));
        }
        Ok(())
    }

    fn ask_owner(
        &mut self,
        asked: Asked,
        question: &Question,
        origin: Origin,
        operation: &str,
        request: &str,
    ) -> Instant {
        let id = Uuid::now_v7();
        let by_command = origin != Origin::App;
        let shown = EventBody::SharingApproval {
            approval_id: id.to_string(),
            operation: operation.to_owned(),
            title: question.title.clone(),
            message: question.message.clone(),
            consent: question.consent.clone(),
            confirm: question.confirm.clone(),
            asker: by_command.then(|| text!("The kodosi command asked for this.")),
            read_seconds: APPROVAL_READ.as_secs(),
        };
        self.tell_apps(&shown);
        if by_command {
            let message = text!("Waiting for your OK in the Kodosi app.");
            self.tell_waiting(request, operation, message);
        }
        let until = Instant::now() + APPROVAL_WAIT;
        self.sharing.approvals.insert(
            id,
            Approval {
                asked,
                question: shown,
                until,
            },
        );
        until
    }

    pub(super) fn tell_waiting(&mut self, request: &str, operation: &str, message: Text) {
        self.emit(EventBody::SharingWaiting {
            request_id: request.to_owned(),
            operation: operation.to_owned(),
            message,
        });
    }

    pub(super) fn answer_sharing(
        &mut self,
        command: &Command,
        approval: &str,
        allow: bool,
        origin: Origin,
    ) -> Result<()> {
        if origin != Origin::App {
            return Err(Error::Refused(text!(
                "Only the Kodosi app can allow sharing."
            )));
        }
        self.expire_approvals();
        let outcome = if allow {
            ApprovalOutcome::Allowed
        } else {
            ApprovalOutcome::Refused
        };
        let asked = self
            .end_approval(parse_id(approval)?, outcome)
            .ok_or_else(|| Error::Refused(text!("This request has already ended.")))?
            .asked;
        self.result(command);
        let refused = Error::NotAllowed(text!("You did not allow this in Kodosi."));
        match asked {
            Asked::Command(held) => {
                let asked = held.command.clone();
                let outcome = if allow {
                    self.run_held(*held)
                } else {
                    Err(refused)
                };
                if let Err(error) = outcome {
                    self.error(&asked, &error);
                }
            }
            Asked::SignIn(sign_in) if allow => drop(sign_in.reply.send(Ok(()))),
            asked @ Asked::SignIn(_) => asked.end(self, &refused),
        }
        Ok(())
    }

    fn end_approval(&mut self, id: Uuid, outcome: ApprovalOutcome) -> Option<Approval> {
        let approval = self.sharing.approvals.remove(&id)?;
        self.tell_apps(&EventBody::SharingApprovalEnded {
            approval_id: id.to_string(),
            outcome,
        });
        Some(approval)
    }

    pub(in crate::runtime) fn expire_approvals(&mut self) {
        let now = Instant::now();
        let ended = self
            .sharing
            .approvals
            .iter()
            .filter(|(_, approval)| approval.until <= now || approval.asked.gone())
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ended {
            if let Some(approval) = self.end_approval(id, ApprovalOutcome::Expired) {
                approval.asked.end(
                    self,
                    &Error::NotAllowed(text!("Kodosi did not get your OK in time.")),
                );
            }
        }
    }

    pub(in crate::runtime) fn forget_approvals(&mut self) {
        let ids = self.sharing.approvals.keys().copied().collect::<Vec<_>>();
        for id in ids {
            if let Some(approval) = self.end_approval(id, ApprovalOutcome::Expired) {
                approval.asked.end(self, &Error::Stale);
            }
        }
        for command in self.sharing.lane.clear() {
            self.error(&command, &Error::Stale);
        }
    }

    pub(in crate::runtime) fn open_questions(&self, client: Uuid) -> Vec<Event> {
        if !self.clients.is_app(client) {
            return Vec::new();
        }
        let questions = self.sharing.approvals.values().map(|approval| {
            let mut event = self.event(approval.question.clone());
            event.recipient = Some(client);
            event
        });
        questions.collect()
    }

    pub(in crate::runtime) fn show_approvals(&mut self, client: Uuid) {
        for event in self.open_questions(client) {
            self.send_event(event);
        }
    }

    pub(in crate::runtime) fn sign_in_asked(&mut self, sign_in: network::SignIn) {
        let running = self.here.taken_by(&sign_in.user_id);
        if running == 0 {
            drop(sign_in.reply.send(Ok(())));
            return;
        }
        let refusal = if self.clients.apps().next().is_none() {
            Some(text!(
                "Close the sessions on this computer, or sign in from the Kodosi app."
            ))
        } else if self.sharing.approvals.len() >= MOST_APPROVALS {
            Some(others_first())
        } else {
            None
        };
        if let Some(refusal) = refusal {
            drop(sign_in.reply.send(Err(network::Error::Text(refusal))));
            return;
        }
        let account = if sign_in.handle.is_empty() {
            short_id(&sign_in.user_id).to_owned()
        } else {
            shown(&sign_in.handle)
        };
        let message = if running == 1 {
            text!(
                "The session on this computer moves to that account. The account gets full control."
            )
        } else {
            text!(
                "The {count} sessions on this computer move to that account. The account gets full control.",
                count = running
            )
        };
        let question = Question {
            title: text!("Sign in as {account}?", account = &account),
            message,
            consent: trusting(account),
            confirm: text!("Sign in"),
        };
        let request = sign_in.request_id.clone();
        self.ask_owner(
            Asked::SignIn(sign_in),
            &question,
            Origin::Command,
            "auth.login.start",
            &request,
        );
    }
}
