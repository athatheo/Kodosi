//! The host of this computer as a command uses it, and what it said so far.

use std::{
    collections::{BTreeMap, HashSet},
    io::{self, Write as _},
    path::Path,
};

use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use super::{
    print_json,
    render::{rows, text},
};
use crate::{
    Error, Result,
    local_host::{self, FromHost},
    protocol::{APPROVAL_WAIT, ClientKind, answer, answer_time},
};

/// The older messages of a project that this command asked for.
pub(super) const EARLIER: &str = "project.earlier";

pub(super) struct Cli {
    client: local_host::Client,
    pub(super) context: Context,
    pub(super) json: bool,
}

impl Cli {
    pub(super) async fn connect(data_root: &Path, json: bool) -> Result<Self> {
        let client = local_host::connect_or_start(data_root, ClientKind::Command).await?;
        let mut context = Context::default();
        for event in &client.initial_events {
            context.observe(event);
        }
        Ok(Self {
            client,
            context,
            json,
        })
    }

    /// The next event of the account that the command works with.
    pub(super) async fn next(&mut self) -> Result<Value> {
        loop {
            if let FromHost::Event { event } = self.client.next().await?
                && self.context.observe(&event)
            {
                return Ok(event);
            }
        }
    }

    pub(super) async fn until(&mut self, kind: &str) -> Result<Value> {
        loop {
            let event = self.next().await?;
            if event["type"] == kind {
                return Ok(event);
            }
        }
    }

    /// Asks the host, and shows on the way what a person has to know or do before the answer comes.
    pub(super) async fn request(&mut self, mut command: Value) -> Result<Value> {
        let operation = command["type"].as_str().unwrap_or_default().to_owned();
        let time = answer_time(&operation);
        // The host does not repeat in its answer what the command is about. A script reads it there.
        let about = if operation.starts_with("project.") {
            "projectId"
        } else {
            "sessionId"
        };
        let subject = command.get(about).cloned();
        let request_id = Uuid::now_v7().to_string();
        command["requestId"] = json!(request_id);
        command["accountUserId"] = json!(self.context.user);
        command["accountEpoch"] = json!(self.context.epoch);
        self.client.command(command).await?;
        let mut deadline = Instant::now() + time;
        loop {
            let said = timeout_at(deadline, self.client.next()).await;
            let late = "The command timed out. Kodosi did not send it again.";
            let said = said.map_err(|_| Error::Other(late.into()))??;
            let FromHost::Event { event } = said else {
                continue;
            };
            if !self.context.observe(&event) {
                continue;
            }
            if let Some(answer) = answer(&event, &request_id) {
                let mut answer = answer.map_err(Error::Other)?;
                if let Some(subject) = subject {
                    answer[about] = subject;
                }
                return Ok(answer);
            }
            if event.get("requestId").is_some_and(|id| *id != request_id) {
                continue;
            }
            let Some(line) = meanwhile(&event, &operation) else {
                continue;
            };
            if event["type"] == "sharing.waiting" {
                deadline = Instant::now() + APPROVAL_WAIT + time;
            }
            if self.json {
                print_json(&event)?;
            } else {
                writeln!(io::stdout().lock(), "{line}")?;
            }
        }
    }

    /// Asks the host and shows its answer, for a person in these words.
    pub(super) async fn run(
        &mut self,
        command: Value,
        words: impl FnOnce(&Value, &Context) -> String,
    ) -> Result<()> {
        let event = self.request(command).await?;
        self.show(&event, &words(&event, &self.context))
    }

    pub(super) fn show(&self, value: &impl serde::Serialize, text: &str) -> Result<()> {
        super::output(value, self.json, text)
    }

    pub(super) fn show_status(&self, text: fn(&Context) -> String) -> Result<()> {
        let context = &self.context;
        let sessions = context.sessions().collect::<Vec<_>>();
        self.show(
            &json!({"accountUserId":context.user,"accountEpoch":context.epoch,"sessions":sessions}),
            &text(context),
        )
    }
}

/// What a person has to know or do before the answer comes. Where the sign-in is goes to every
/// client, so a command shows a page only when it asked for that sign-in or deletion itself.
fn meanwhile(event: &Value, operation: &str) -> Option<String> {
    match (event["type"].as_str()?, operation) {
        ("account.state", "auth.login.start") => {
            let page = event["codePage"].as_str()?;
            Some(format!("Open {page} and enter {}", text(event, "code")))
        }
        ("account.state", "auth.deleteAccount") => {
            let page = event["deletion"]["page"].as_str()?;
            Some(format!("Open {page} and confirm the deletion"))
        }
        ("sharing.waiting", _) => Some(text(event, "message")),
        _ => None,
    }
}

/// Words for a person that need nothing of the answer.
pub(super) fn said(words: &str) -> impl FnOnce(&Value, &Context) -> String {
    move |_, _| words.to_owned()
}

/// The account that a command works with, and what the host said last about it.
#[derive(Default)]
pub(super) struct Context {
    pub(super) user: Option<String>,
    epoch: u64,
    latest: BTreeMap<String, Value>,
}

impl Context {
    /// Takes over an event, unless it is about an earlier account.
    pub(super) fn observe(&mut self, event: &Value) -> bool {
        let Some(kind) = event["type"].as_str() else {
            return false;
        };
        if let Some(epoch) = event["accountEpoch"].as_u64() {
            if epoch < self.epoch {
                return false;
            }
            if epoch > self.epoch {
                self.latest.clear();
            }
            self.epoch = epoch;
            self.user = event["accountUserId"].as_str().map(str::to_owned);
        }
        if event.get("requestId").is_none() || kind == EARLIER {
            let place = match kind {
                "project.snapshot" => event["content"]["projectId"].as_str().unwrap_or(kind),
                _ => kind,
            };
            self.latest.insert(place.to_owned(), event.clone());
        }
        true
    }

    /// The newest event of a kind, or the ID of a project for its content.
    pub(super) fn latest(&self, kind: &str) -> &Value {
        self.latest.get(kind).unwrap_or_default()
    }

    pub(super) fn sessions(&self) -> impl Iterator<Item = &Value> {
        rows(self.latest("sessions.snapshot"), "sessions")
    }

    /// Whether no session is missing in the list.
    pub(super) fn lists_all(&self) -> bool {
        self.latest("sessions.snapshot")["complete"] == true
    }

    pub(super) fn names(&self) -> HashSet<&str> {
        self.sessions()
            .filter_map(|session| session["name"].as_str())
            .collect()
    }

    pub(super) fn session_id(&self, reference: &str) -> Result<Uuid> {
        let matches = referred(self.sessions(), ("id", "name"), reference);
        let id = only(&matches, "session", reference, "kodosi session list")?;
        Uuid::parse_str(id).map_err(|_| Error::Stale)
    }

    pub(super) fn session(&self, id: Uuid) -> Result<&Value> {
        let id = id.to_string();
        let mut sessions = self.sessions();
        sessions
            .find(|session| session["id"] == *id)
            .ok_or(Error::NotFound)
    }

    pub(super) fn incarnation(&self, id: Uuid) -> Result<&str> {
        self.session(id)?["incarnationId"]
            .as_str()
            .ok_or(Error::Stale)
    }

    /// A command for one session, as it runs now.
    pub(super) fn for_session(&self, kind: &str, id: Uuid) -> Result<Value> {
        let incarnation = self.incarnation(id)?;
        Ok(json!({"type":kind,"sessionId":id,"expectedRuntimeIncarnationId":incarnation}))
    }
}

pub(super) fn referred<'a>(
    entries: impl IntoIterator<Item = &'a Value>,
    (id, name): (&str, &str),
    reference: &str,
) -> Vec<&'a str> {
    let entries = entries.into_iter().filter_map(|entry| {
        Some((
            entry[id].as_str()?,
            entry[name].as_str().unwrap_or_default(),
        ))
    });
    crate::ids::referred(reference, entries)
}

pub(super) fn only<'a>(
    matches: &[&'a str],
    kind: &str,
    reference: &str,
    list: &str,
) -> Result<&'a str> {
    match matches {
        [one] => Ok(one),
        [] => Err(Error::Invalid(format!(
            "No {kind} matches \"{reference}\". Run `{list}`."
        ))),
        _ => Err(Error::Invalid(format!(
            "More than one {kind} matches \"{reference}\". Use the ID from `{list}`."
        ))),
    }
}

pub(super) fn path(value: &Path) -> Result<String> {
    kodosi_os::fs::canonicalize(value)?
        .into_string()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path is not UTF-8").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_shows_only_the_page_of_a_sign_in_or_a_deletion_that_it_asked_for() {
        let state = |fields: Value| {
            let mut state = json!({"type":"account.state","step":"browser"});
            state
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            state
        };
        let with_a_code =
            state(json!({"codePage":"https://auth.example/device#ABCD","code":"ABCD"}));
        let asked = meanwhile(&with_a_code, "auth.login.start");
        let line = "Open https://auth.example/device#ABCD and enter ABCD";
        assert_eq!(asked.as_deref(), Some(line));
        assert_eq!(meanwhile(&with_a_code, "session.wait"), None);

        let in_an_app = state(json!({"page":"https://auth.example/auth"}));
        assert_eq!(meanwhile(&in_an_app, "auth.login.start"), None);
        assert_eq!(meanwhile(&in_an_app, "session.wait"), None);

        let deleting = state(json!({"deletion":{"page":"https://auth.example/delete"}}));
        assert!(meanwhile(&deleting, "auth.deleteAccount").is_some());
        assert_eq!(meanwhile(&deleting, "canvas.browser"), None);
    }
}
