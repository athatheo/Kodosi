//! What the owner is asked before someone gets access.

use uuid::Uuid;

use super::{
    super::Runtime,
    Origin, computer_of,
    facts::{Facts, invited, person},
    shown,
};
use crate::{
    Command, Error, Result,
    identity::{
        friends::{fingerprint, parse_invite},
        link_code::typed_code,
    },
    ids::parse_id,
    network,
    text::{Arg, Text},
};

pub(in crate::runtime) enum Gate {
    Open,
    Ask(Box<Question>),
}

impl Gate {
    fn ask(question: Question) -> Self {
        Self::Ask(Box::new(question))
    }
}

pub(in crate::runtime) struct Question {
    pub(in crate::runtime) title: Text,
    pub(in crate::runtime) message: Text,
    pub(in crate::runtime) consent: Text,
    pub(in crate::runtime) confirm: Text,
}

impl Runtime {
    pub(in crate::runtime) fn gate(
        &self,
        command: &Command,
        origin: Origin,
        facts: &Facts,
    ) -> Result<Gate> {
        let me = self
            .scope
            .user
            .as_deref()
            .ok_or_else(|| Error::from(network::Error::SignedOut))?;
        match command {
            Command::ShareSession { user_ids, .. } => self.share_gate(command, me, user_ids, facts),
            Command::AttachSession {
                project_id: Some(project),
                ..
            } => self.attach_gate(command, me, project, facts),
            Command::CreateSession {
                project_id: Some(project),
                request_id,
                ..
            } => self.create_gate(me, project, request_id, facts),
            Command::InviteProject {
                project_id,
                user_id,
                ..
            } => Ok(Gate::ask(self.invite_question(project_id, user_id, facts))),
            Command::Befriend { username, .. } | Command::AcceptFriend { username, .. } => {
                match &facts.account {
                    Some(Err(why)) => return Err(Error::Text(why.clone())),
                    Some(Ok(account)) if account == me => {
                        return Err(Error::Refused(text!("Choose another person.")));
                    }
                    _ => {}
                }
                Ok(Gate::ask(
                    self.friend_question(command, me, username, facts),
                ))
            }
            Command::TrustFriend { username, .. } => Ok(self.trust_gate(username, facts)),
            Command::VerifyFriend {
                username, invite, ..
            } => Ok(self.verify_gate(command, me, username, invite, facts)),
            Command::ApproveDevice { code, .. } if origin == Origin::Command => {
                device_gate(code, facts)
            }
            Command::OfferDevice { .. } if origin == Origin::Command => Ok(Gate::ask(Question {
                title: text!("Show a code that adds a device to your account?"),
                message: text!(
                    "A device that uses the code joins your account and gets full control of your sessions."
                ),
                consent: text!("I asked for this code to add a device of mine."),
                confirm: text!("Show code"),
            })),
            Command::CreateRecoveryKey { .. } if origin == Origin::Command => {
                Ok(Gate::ask(Question {
                    title: text!("Make a new recovery key?"),
                    message: text!(
                        "With the key and your sign-in, a device can join your account and get full control of your sessions. Your earlier key stops working."
                    ),
                    consent: text!("I asked for a new recovery key."),
                    confirm: text!("Make key"),
                }))
            }
            _ => Ok(Gate::Open),
        }
    }

    fn share_gate(
        &self,
        command: &Command,
        me: &str,
        users: &[String],
        facts: &Facts,
    ) -> Result<Gate> {
        let id = self.command_session(command)?;
        let Some(terminal) = self.owned_terminal(id) else {
            return Ok(Gate::Open);
        };
        let added = self.added(command, me)?;
        if added.is_empty() {
            return Ok(Gate::Open);
        }
        if let Some(friends) = &facts.friends {
            let users = users.iter().cloned().collect();
            network::shareable(&friends.list, &friends.changed, &users)?;
        }
        let directory = self.directory();
        let named = added
            .iter()
            .map(|user| person(facts, &directory, user))
            .collect();
        let Some((people, one)) = listed(named) else {
            return Ok(Gate::Open);
        };
        let computer = computer_of(&terminal);
        let message = if one {
            text!(
                "{person} gets full control: they can type anything as you on {computer}.",
                person = people.clone(),
                computer = &computer
            )
        } else {
            text!(
                "{people} get full control: they can type anything as you on {computer}.",
                people = people.clone(),
                computer = &computer
            )
        };
        Ok(Gate::ask(Question {
            title: text!(
                "Share “{session}” with {people}?",
                session = shown(&terminal.name),
                people = people.clone()
            ),
            message,
            consent: trusting(people),
            confirm: text!("Share"),
        }))
    }

    pub(super) fn added(&self, command: &Command, me: &str) -> Result<Vec<String>> {
        let Command::ShareSession {
            user_ids,
            expected_user_ids,
            ..
        } = command
        else {
            return Ok(Vec::new());
        };
        let id = self.command_session(command)?;
        let Some(terminal) = self.owned_terminal(id) else {
            return Ok(Vec::new());
        };
        let kept =
            |user: &String| terminal.shared_with.contains(user) && expected_user_ids.contains(user);
        Ok(user_ids
            .iter()
            .filter(|user| user.as_str() != me && !kept(user))
            .cloned()
            .collect())
    }

    fn attach_gate(
        &self,
        command: &Command,
        me: &str,
        project: &str,
        facts: &Facts,
    ) -> Result<Gate> {
        let id = self.command_session(command)?;
        let Some(terminal) = self.owned_terminal(id) else {
            return Ok(Gate::Open);
        };
        let target = parse_id(project)?;
        let now = self.placement(id, facts);
        if now
            .as_ref()
            .is_some_and(|spot| spot.project == Some(target))
        {
            return Ok(Gate::Open);
        }
        let access = now.as_ref().map_or(&[][..], |spot| spot.people.as_slice());
        let label = self.project_label(project);
        let gaining = self.gaining(me, target, access, facts);
        if now.is_some() && gaining.as_ref().is_some_and(Vec::is_empty) {
            return Ok(Gate::Open);
        }
        let (mut message, consent) = in_project(gaining, &label);
        if let Some(left) = now.and_then(|spot| spot.project) {
            let leaving = text!(
                "It leaves {project}.",
                project = self.project_label(&left.to_string())
            );
            message = sentences(message, leaving);
        }
        Ok(Gate::ask(Question {
            title: text!(
                "Share “{session}” with {project}?",
                session = shown(&terminal.name),
                project = label
            ),
            message,
            consent,
            confirm: text!("Share"),
        }))
    }

    fn create_gate(&self, me: &str, project: &str, request: &str, facts: &Facts) -> Result<Gate> {
        if self.here.started_by(request) {
            return Ok(Gate::Open);
        }
        let gaining = self.gaining(me, parse_id(project)?, &[], facts);
        if gaining.as_ref().is_some_and(Vec::is_empty) {
            return Ok(Gate::Open);
        }
        let label = self.project_label(project);
        let (message, consent) = in_project(gaining, &label);
        Ok(Gate::ask(Question {
            title: text!("Start the new session in {project}?", project = label),
            message,
            consent,
            confirm: text!("Start"),
        }))
    }

    fn gaining(
        &self,
        me: &str,
        project: Uuid,
        access: &[String],
        facts: &Facts,
    ) -> Option<Vec<String>> {
        let verified = facts.members.get(&project)?.verified.as_ref()?;
        let friends = &facts.friends.as_ref()?.list.friends;
        let directory = self.directory();
        Some(
            verified
                .iter()
                .filter(|user| {
                    user.as_str() != me && !access.contains(user) && friends.contains_key(*user)
                })
                .map(|user| person(facts, &directory, user))
                .collect(),
        )
    }

    fn invite_question(&self, project: &str, user: &str, facts: &Facts) -> Question {
        let person = person(facts, &self.directory(), user);
        let target = Uuid::parse_str(project).ok();
        let terminals = self.spots(facts).map_or_else(
            || {
                self.session_entries()
                    .filter(|entry| entry.is_owner && entry.project_id.as_deref() == Some(project))
                    .count()
            },
            |spots| {
                spots
                    .iter()
                    .filter(|spot| target.is_some() && spot.project == target)
                    .count()
            },
        );
        let message = match terminals {
            0 => text!(
                "{person} sees its chat and tasks and gets full control of your sessions in it.",
                person = &person
            ),
            1 => text!(
                "{person} sees its chat and tasks and gets full control of your session in it.",
                person = &person
            ),
            count => text!(
                "{person} sees its chat and tasks and gets full control of your {count} sessions in it.",
                person = &person,
                count = count
            ),
        };
        Question {
            title: text!(
                "Invite {person} to {project}?",
                person = &person,
                project = self.project_label(project)
            ),
            message,
            consent: trusting(person),
            confirm: text!("Invite"),
        }
    }

    fn friend_question(
        &self,
        command: &Command,
        me: &str,
        username: &str,
        facts: &Facts,
    ) -> Question {
        let (handle, root) = invited(username);
        let signed = facts.friends.as_ref().map(|friends| &friends.list);
        let stranger = |user: &String| {
            user.as_str() != me && !signed.is_some_and(|list| list.friends.contains_key(user))
        };
        let mut projects = Vec::new();
        let mut terminals = 0;
        for (project, count) in self.holding(facts).unwrap_or_default() {
            let Some(membership) = facts.members.get(&project) else {
                continue;
            };
            let Some(verified) = &membership.verified else {
                continue;
            };
            if membership.listed.iter().any(|member| {
                member.handle.eq_ignore_ascii_case(&handle)
                    && verified.contains(&member.user_id)
                    && stranger(&member.user_id)
            }) {
                projects.push(project);
                terminals += count;
            }
        }
        let person = self.friend_named(facts, &handle);
        let reach = match projects.as_slice() {
            [] => text!("Friends you share a session or project with get full control of it."),
            [project] if terminals == 1 => text!(
                "{person} is in {project} with your session there. As your friend, they get full control of it.",
                person = &person,
                project = self.project_label(&project.to_string())
            ),
            [project] => text!(
                "{person} is in {project} with your sessions there. As your friend, they get full control of them.",
                person = &person,
                project = self.project_label(&project.to_string())
            ),
            _ => text!(
                "{person} is in projects with {count} of your sessions. As your friend, they get full control of them.",
                person = &person,
                count = terminals
            ),
        };
        let mut message = sentences(
            reach,
            text!("Be friends only with people you would let use your computer."),
        );
        if let Some(root) = root {
            message = sentences(message, identity_in(&root));
        }
        let accepts = match command {
            Command::AcceptFriend { .. } => true,
            Command::Befriend { .. } => self.directory().asked_by(&handle),
            _ => false,
        };
        let (title, confirm) = if accepts {
            (
                text!("Accept {person} as a friend?", person = &person),
                text!("Accept"),
            )
        } else {
            (
                text!("Add {person} as a friend?", person = &person),
                text!("Add"),
            )
        };
        Question {
            title,
            message,
            consent: trusting(person),
            confirm,
        }
    }

    fn trust_gate(&self, username: &str, facts: &Facts) -> Gate {
        let handle = username.trim();
        let user = match &facts.friends {
            Some(friends) => match friends.list.trustable(handle) {
                Some((user, _)) => Some(user.as_str()),
                None => return Gate::Open,
            },
            None => None,
        };
        let person = self.friend_named(facts, handle);
        Gate::ask(Question {
            title: text!("Trust the new identity of {person}?", person = &person),
            message: sentences(
                self.holder(facts, user, &person),
                text!("Trust it only if they told you that their identity changed."),
            ),
            consent: text!(
                "{person} told me that their identity changed.",
                person = &person
            ),
            confirm: text!("Trust"),
        })
    }

    fn verify_gate(
        &self,
        command: &Command,
        me: &str,
        username: &str,
        invite: &str,
        facts: &Facts,
    ) -> Gate {
        let Some((handle, root)) =
            parse_invite(invite).filter(|(handle, _)| handle.eq_ignore_ascii_case(username.trim()))
        else {
            return Gate::Open;
        };
        let signed = facts
            .friends
            .as_ref()
            .map(|friends| (friends.list.by_handle(&handle), &friends.changed));
        let mut question = if let Some((None, _)) = signed {
            self.friend_question(command, me, &handle, facts)
        } else {
            let person = self.friend_named(facts, &handle);
            let known = signed.and_then(|(friend, changed)| {
                friend.map(|(user, friend)| {
                    (user, friend.root() == Some(root) && !changed.contains(user))
                })
            });
            let (title, confirm) = if known.is_some_and(|(_, same)| same) {
                (text!("Verify {person}?", person = &person), text!("Verify"))
            } else {
                (
                    text!("Trust the new identity of {person}?", person = &person),
                    text!("Trust"),
                )
            };
            Question {
                title,
                message: self.holder(facts, known.map(|(user, _)| user.as_str()), &person),
                consent: text!("This invite came from {person}.", person = &person),
                confirm,
            }
        };
        question.message = sentences(question.message, identity_in(&root));
        Gate::ask(question)
    }

    fn holder(&self, facts: &Facts, user: Option<&str>, person: &str) -> Text {
        if user.is_none_or(|user| self.reached(facts, |shared| shared == user)) {
            text!(
                "Whoever holds it gets full control of your sessions shared with {person}.",
                person = person
            )
        } else {
            text!(
                "Whoever holds it can act as {person}, with full control of each session and project that you share with them.",
                person = person
            )
        }
    }
}

fn device_gate(code: &str, facts: &Facts) -> Result<Gate> {
    let device = match &facts.device {
        Some(Ok(label)) => shown(label),
        Some(Err(why)) => return Err(Error::Text(why.clone())),
        None => {
            return Err(Error::Invalid(
                "the device of the code was not read".to_owned(),
            ));
        }
    };
    let message = typed_code(code).map_or_else(
        || text!("It gets full control of your sessions. Approve it only if it is yours."),
        |code| {
            text!(
                "It gets full control of your sessions. Approve it only if it is yours and shows the code {code}.",
                code = code
            )
        },
    );
    Ok(Gate::ask(Question {
        title: text!(
            "Add the device “{device}” to your account?",
            device = &device
        ),
        message,
        consent: text!("“{device}” is my device.", device = device),
        confirm: text!("Approve"),
    }))
}

fn identity_in(root: &crate::identity::pins::Root) -> Text {
    text!(
        "The identity in the invite starts with {fingerprint}.",
        fingerprint = fingerprint(root)
    )
}

fn listed(mut names: Vec<String>) -> Option<(Arg, bool)> {
    names.sort_by_key(|name| name.to_lowercase());
    let list = match names.as_slice() {
        [] => return None,
        [only] => Arg::from(only),
        [first, second] => Arg::from(text!(
            "{first} and {second}",
            first = first,
            second = second
        )),
        [first, second, third] => Arg::from(text!(
            "{first}, {second} and {third}",
            first = first,
            second = second,
            third = third
        )),
        [first, second, rest @ ..] => Arg::from(text!(
            "{first}, {second} and {count} others",
            first = first,
            second = second,
            count = rest.len()
        )),
    };
    Some((list, names.len() == 1))
}

/// Who gets control of a session in the project, and what its owner agrees to. Without names all members are meant.
fn in_project(gaining: Option<Vec<String>>, project: &str) -> (Text, Text) {
    let Some((people, one)) = gaining.and_then(listed) else {
        return (
            text!(
                "Your friends in {project} get full control of this session. This includes friends who join later.",
                project = project
            ),
            trusting_members(project),
        );
    };
    let message = if one {
        text!(
            "{person} gets full control of this session. Your friends who join later get the same access.",
            person = people.clone()
        )
    } else {
        text!(
            "{people} get full control of this session. Your friends who join later get the same access.",
            people = people.clone()
        )
    };
    (message, trusting(people))
}

fn sentences(sentence: Text, next: Text) -> Text {
    text!("{sentence} {next}", sentence = sentence, next = next)
}

pub(super) fn trusting(people: impl Into<Arg>) -> Text {
    text!("I trust {people} with my computer.", people = people.into())
}

fn trusting_members(project: &str) -> Text {
    text!(
        "I trust the members of {project} with my computer.",
        project = project
    )
}
