//! The commands that start, read, type into, share and follow a session.

use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::time::timeout;
use uuid::Uuid;

use super::{
    account, agents,
    arguments::{Action, AgentChoices, SessionAction, StartOptions, WaitState},
    devices, friends,
    link::{Cli, Context, path, said},
    print_json, projects,
    render::{rows, short, table, text, titled},
    terminal, this_session,
};
use crate::{Error, Result, ids::short_id};

/// How long a session that has just started may need until the server knows it.
const PUBLISHING: Duration = Duration::from_secs(10);

pub(super) async fn run(action: SessionAction, cli: &mut Cli, data_root: &Path) -> Result<()> {
    let id = targeted(&action).map(|session| cli.context.session_id(session));
    match (action, id.transpose()?) {
        (SessionAction::List, _) => cli.show_status(listed),
        (SessionAction::Start(options), _) => {
            let command = start(*options, cli).await?;
            cli.run(command, started).await
        }
        (
            SessionAction::Resume {
                provider,
                conversation,
                directory,
                name,
            },
            _,
        ) => {
            let label = provider.agent().label().to_owned();
            let name = name.unwrap_or_else(|| crate::names::unused(label, &cli.context.names()));
            let command = json!({"type":"session.create","name":name,"workingDir":path(&directory)?,"resume":{"provider":provider,"nativeConversationId":conversation}});
            cli.run(command, started).await
        }
        (SessionAction::Info { .. }, Some(id)) => {
            let entry = cli.context.session(id)?;
            cli.show(entry, &details(entry, &cli.context))
        }
        (SessionAction::Attach { .. }, Some(id)) => attach(cli, data_root, id).await,
        (SessionAction::Share { friends, .. }, Some(id)) => share(cli, id, &friends, true).await,
        (SessionAction::Unshare { friends, .. }, Some(id)) => share(cli, id, &friends, false).await,
        (SessionAction::Show { .. }, Some(id)) => {
            let command = json!({"type":"session.show","sessionId":id});
            let words = said("The Kodosi app shows the session when it is open.");
            cli.run(command, words).await
        }
        (action, Some(id)) => {
            let (kind, through_view, fields, words) = on_session(action)?;
            let mut command = cli.context.for_session(kind, id)?;
            if let (Some(command), Value::Object(fields)) = (command.as_object_mut(), fields) {
                command.extend(fields);
            }
            if through_view {
                open_remote(cli, id).await?;
            }
            let words =
                |event: &Value, _: &Context| event["text"].as_str().unwrap_or(words).to_owned();
            cli.run(command, words).await
        }
        (_, None) => Err(Error::Invalid("unexpected command".into())),
    }
}

fn started(event: &Value, context: &Context) -> String {
    let id = event["sessionId"].as_str().unwrap_or_default();
    let mut sessions = context.sessions();
    let entry = sessions.find(|session| session["id"] == id);
    let name = entry.map_or_else(|| "the session".to_owned(), |entry| text(entry, "name"));
    let id = short_id(id);
    format!("Started {name} ({id}). Open it: kodosi session attach {id}")
}

async fn start(options: StartOptions, cli: &mut Cli) -> Result<Value> {
    let StartOptions {
        name,
        directory,
        computer,
        project,
        branch,
        agent,
        choices,
        prompt,
    } = options;
    let agent = agent.map(|agent| agent_start(&agent, &choices));
    let agent = agent.transpose()?;
    let project = match project {
        Some(reference) => Some(projects::id(cli, &reference).await?),
        None => None,
    };
    let computer = match computer {
        Some(reference) => devices::computer(cli, &reference).await?,
        None => None,
    };
    if computer.is_some() && branch.is_some() && directory.is_none() {
        return Err(Error::Invalid(
            "Give --directory, the repository on that computer, for a new branch there.".into(),
        ));
    }
    let name = name.or_else(|| branch.clone()).unwrap_or_default();
    let directory = directory.or_else(|| branch.as_ref().map(|_| PathBuf::from(".")));
    let directory = match (directory, &computer) {
        (None, _) => None,
        (Some(directory), Some(computer)) => Some(remote_folder(cli, computer, directory).await?),
        (Some(directory), None) => Some(path(&directory)?),
    };
    Ok(
        json!({"type":"session.create","name":name,"workingDir":directory,"projectId":project,"branch":branch,"agent":agent,"prompt":prompt,"computer":computer}),
    )
}

fn agent_start(agent: &str, choices: &AgentChoices) -> Result<Value> {
    let AgentChoices {
        account,
        model,
        effort,
        context,
        permissions,
        output,
        fast,
        chat,
    } = choices;
    Ok(
        json!({"agent":agents::named(agent)?,"account":account,"model":model,"effort":effort,"context":context,"permissions":permissions,"output":output,"fast":fast,"chat":chat}),
    )
}

async fn remote_folder(cli: &mut Cli, computer: &str, directory: PathBuf) -> Result<String> {
    let directory = directory
        .into_string()
        .map_err(|_| Error::Invalid("The folder must be text.".into()))?;
    let bytes = directory.as_bytes();
    if directory.starts_with(['/', '\\'])
        || bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
    {
        return Ok(directory);
    }
    let listed = cli
        .request(json!({"type":"folders.list","computer":computer}))
        .await?;
    let home = listed["folders"]["home"]
        .as_str()
        .ok_or_else(|| Error::Other("The other computer did not name its home folder.".into()))?;
    let rest = match directory.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => rest,
        _ => directory.as_str(),
    }
    .trim_start_matches(['/', '\\']);
    let separator = if home.contains('\\') { '\\' } else { '/' };
    Ok(if rest.is_empty() {
        home.to_owned()
    } else {
        format!("{}{separator}{rest}", home.trim_end_matches(separator))
    })
}

/// The command, whether it goes through an open view of the session, its own fields, and what a
/// person reads when the answer has no text.
fn on_session(action: SessionAction) -> Result<(&'static str, bool, Value, &'static str)> {
    const SENT: &str = "Sent to the terminal.";
    Ok(match action {
        SessionAction::Run { agent, choices, .. } => (
            "session.run",
            false,
            json!({"agent":agent_start(&agent, &choices)?}),
            "The agent is starting in the session.",
        ),
        SessionAction::Read {
            history,
            conversation,
            ..
        } => (
            "session.read",
            true,
            json!({"history":history,"conversation":conversation}),
            "",
        ),
        SessionAction::Keys { keys, .. } => {
            let text = keys.iter().map(|key| key_text(key));
            let text = text.collect::<Result<String>>()?;
            ("session.input", true, json!({"text":text}), SENT)
        }
        SessionAction::Message { text, agent, .. } => {
            let agent = agent.or_else(|| {
                std::env::var_os(crate::dosi::TOKEN_VARIABLE).map(|_| "Dosi".to_owned())
            });
            (
                "session.message",
                true,
                json!({"text":text,"fromSessionId":this_session(),"agent":agent}),
                "Kodosi gave the message to the agent.",
            )
        }
        SessionAction::Agent {
            model,
            effort,
            context,
            fast,
            permissions,
            ..
        } => (
            "session.agent",
            true,
            json!({"change":{"model":model,"effort":effort,"context":context,"fast":fast,"permissions":permissions}}),
            "Done.",
        ),
        SessionAction::Input { text, enter, .. } => (
            "session.input",
            true,
            json!({"text":text,"enter":enter}),
            SENT,
        ),
        SessionAction::Rename { name, .. } => {
            ("session.rename", false, json!({"name":name}), "Done.")
        }
        SessionAction::Close { .. } => ("session.close", true, json!({}), "The session is closed."),
        SessionAction::Interrupt { .. } => ("session.interrupt", true, json!({}), "Done."),
        SessionAction::Leave { .. } => ("session.leave", false, json!({}), "You left the session."),
        SessionAction::File { files, .. } => {
            let files = files.iter().map(std::path::absolute);
            let files = files.collect::<io::Result<Vec<_>>>()?;
            (
                "session.paste",
                true,
                json!({"files":files}),
                "Kodosi pasted the paths of the files.",
            )
        }
        _ => return Err(Error::Invalid("unexpected command".into())),
    })
}

async fn share(cli: &mut Cli, id: Uuid, names: &[String], add: bool) -> Result<()> {
    friends::listed(cli).await?;
    let known = cli.context.latest("friends.snapshot");
    let chosen = names.iter().map(|name| friends::find(known, name));
    let chosen = chosen.collect::<Result<BTreeSet<_>>>()?;
    published(cli, id).await;
    let current: BTreeSet<_> = with(cli.context.session(id)?).collect();
    let users = if add {
        &current | &chosen
    } else if chosen.is_empty() {
        BTreeSet::new()
    } else {
        &current - &chosen
    };
    let mut command = cli.context.for_session("session.share", id)?;
    command["userIds"] = json!(users);
    command["expectedUserIds"] = json!(current);
    let words = |_: &Value, context: &Context| {
        let session = context.session(id).unwrap_or_default();
        let users = match handles(&users, context) {
            nobody if nobody.is_empty() => "nobody".to_owned(),
            users => users,
        };
        format!("{} is shared with {users}.", text(session, "name"))
    };
    cli.run(command, words).await
}

/// Waits a moment for the server to know a session that has just started.
pub(super) async fn published(cli: &mut Cli, id: Uuid) {
    let is_known = |context: &Context| {
        let session = context.session(id);
        session.is_ok_and(|session| session["hostDeviceId"].is_string())
    };
    let known = async {
        while !is_known(&cli.context) {
            cli.next().await?;
        }
        Ok::<_, Error>(())
    };
    drop(timeout(PUBLISHING, known).await);
}

/// A session of another computer takes commands only while this computer views it.
async fn open_remote(cli: &mut Cli, session: Uuid) -> Result<()> {
    if cli.context.session(session)?["kind"] != "remote" {
        return Ok(());
    }
    let command = json!({"type":"session.openRemote","sessionId":session});
    cli.request(command).await.map(drop)
}

async fn attach(cli: &mut Cli, data_root: &Path, session: Uuid) -> Result<()> {
    open_remote(cli, session).await?;
    cli.request(
        json!({"type":"app.shows","sessionIds":[session],"dosi":false,"watching":true,"onScreen":false}),
    )
    .await?;
    let attached = terminal::attach(data_root, session);
    tokio::pin!(attached);
    loop {
        tokio::select! {
            result = &mut attached => return result,
            event = cli.next() => { event?; }
        }
    }
}

fn targeted(action: &SessionAction) -> Option<&str> {
    match action {
        SessionAction::List | SessionAction::Start(_) | SessionAction::Resume { .. } => None,
        SessionAction::Info { session }
        | SessionAction::Show { session }
        | SessionAction::Read { session, .. }
        | SessionAction::Keys { session, .. }
        | SessionAction::Wait { session, .. }
        | SessionAction::Run { session, .. }
        | SessionAction::Attach { session }
        | SessionAction::Message { session, .. }
        | SessionAction::Agent { session, .. }
        | SessionAction::Input { session, .. }
        | SessionAction::File { session, .. }
        | SessionAction::Rename { session, .. }
        | SessionAction::Close { session }
        | SessionAction::Interrupt { session }
        | SessionAction::Share { session, .. }
        | SessionAction::Unshare { session, .. }
        | SessionAction::Leave { session } => Some(session),
    }
}

/// Asks for the list again when the command shows it, or needs a session that the host did not name yet. With that
/// the host also asks the person's other computers for the folders and titles of their sessions, which nobody else
/// asks for while no app is on the screen. Without a network the answer fails at once, and the command goes on.
pub(super) async fn refresh(action: &Action, cli: &mut Cli) {
    let context = &cli.context;
    let needed = match action {
        Action::Status | Action::Session(SessionAction::List) => true,
        Action::Session(action) => {
            targeted(action).is_some_and(|session| context.session_id(session).is_err())
        }
        _ => false,
    };
    if needed && context.user.is_some() {
        let listed = cli.request(json!({"type":"session.list"}));
        drop(timeout(Duration::from_secs(5), listed).await);
    }
}

impl WaitState {
    const fn name(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Prompt => "prompt",
            Self::Closed => "closed",
        }
    }

    fn reached(self, entry: Option<&Value>) -> bool {
        let Some(entry) = entry else {
            return matches!(self, Self::Closed);
        };
        match self {
            Self::Working => entry["working"] == true,
            Self::Waiting => entry["waiting"] == "blocked",
            Self::Done => entry["waiting"] == "done",
            Self::Failed => entry["waiting"] == "error",
            Self::Prompt => entry["prompt"] == true,
            Self::Closed => false,
        }
    }
}

pub(super) async fn wait(
    cli: &mut Cli,
    session: &str,
    until: &[WaitState],
    seconds: u64,
) -> Result<u8> {
    let id = cli.context.session_id(session)?;
    let entry_of = |context: &Context| context.session(id).ok().cloned();
    let reached = timeout(Duration::from_secs(seconds), async {
        // Only a new list with all sessions says that this one is gone.
        let mut listed = true;
        loop {
            let entry = entry_of(&cli.context);
            if listed || entry.is_some() {
                let mut states = until.iter();
                if let Some(state) = states.find(|state| state.reached(entry.as_ref())) {
                    return Ok((state.name(), entry));
                }
                let closed = || Some("The session closed.".to_owned());
                if let Some(ended) = entry.as_ref().map_or_else(closed, offline) {
                    return Err(Error::Other(ended));
                }
            }
            listed = cli.next().await?["type"] == "sessions.snapshot" && cli.context.lists_all();
        }
    });
    if let Ok(reached) = reached.await {
        let (state, entry) = reached?;
        cli.show(&json!({"state":state,"session":entry}), state)?;
        return Ok(0);
    }
    let entry = entry_of(&cli.context);
    let current = entry.as_ref().map(state).filter(|state| !state.is_empty());
    if cli.json {
        print_json(&json!({
            "timedOut": true,
            "afterSeconds": seconds,
            "currentState": current,
            "session": entry,
        }))?;
        return Ok(1);
    }
    Err(Error::Other(match current {
        Some(state) => format!("Timed out after {seconds}s. The session is {state}."),
        None => format!("Timed out after {seconds}s."),
    }))
}

fn key_text(key: &str) -> Result<String> {
    let named = match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => "\r",
        "tab" => "\t",
        "escape" | "esc" => "\u{1b}",
        "backspace" => "\u{7f}",
        "delete" => "\u{1b}[3~",
        "up" => "\u{1b}[A",
        "down" => "\u{1b}[B",
        "right" => "\u{1b}[C",
        "left" => "\u{1b}[D",
        "home" => "\u{1b}[H",
        "end" => "\u{1b}[F",
        "pageup" => "\u{1b}[5~",
        "pagedown" => "\u{1b}[6~",
        "space" => " ",
        other => {
            if let Some(&[letter @ b'a'..=b'z']) = other.strip_prefix("ctrl-").map(str::as_bytes) {
                return Ok(char::from(letter - b'a' + 1).to_string());
            }
            return Err(Error::Invalid(format!(
                "Unknown key {key}. Use enter, tab, escape, backspace, delete, up, down, left, right, home, end, pageup, pagedown, space or ctrl- and a letter."
            )));
        }
    };
    Ok(named.to_owned())
}

pub(super) fn status(context: &Context) -> String {
    format!("{}\n{}", account::shown(context), listed(context))
}

fn listed(context: &Context) -> String {
    let sessions = context
        .sessions()
        .filter(|session| session["hidden"] != true);
    let sessions = sessions.map(|session| {
        [
            text(session, "name"),
            place(session),
            state(session),
            shared_with(session, context),
            short(session, "id"),
        ]
    });
    titled(["NAME", "WHERE", "STATE", "SHARED WITH", "ID"], sessions)
        .unwrap_or_else(|| "No sessions. Start one: kodosi session start".to_owned())
}

fn details(session: &Value, context: &Context) -> String {
    let mut rows = [
        ("Name", text(session, "name")),
        ("Where", place(session)),
        ("State", state(session)),
        ("Message", text(session, "activity")),
        ("Note", text(session, "programNote")),
        ("Folder", text(session, "workingDir")),
        ("Project", text(session, "projectName")),
        ("Shared with", shared_with(session, context)),
        ("ID", text(session, "id")),
    ]
    .map(|(title, value)| [title.to_owned(), value])
    .to_vec();
    rows.retain(|[_, value]| !value.is_empty());
    table(&rows)
}

fn place(session: &Value) -> String {
    if session["kind"] == "local" {
        return "this computer".to_owned();
    }
    let host = text(session, "hostName");
    if session["isOwner"] == true {
        host
    } else {
        format!("{}, {host}", text(session, "ownerName"))
    }
}

fn state(session: &Value) -> String {
    let status = session["status"].as_str().unwrap_or_default();
    let connection = session["connectionState"].as_str().unwrap_or_default();
    let state = match (connection, status) {
        _ if session["kind"] == "local" => status,
        (_, "offline") => "computer offline",
        ("connected", "reconnecting") => "reconnecting",
        ("connected", _) => "open",
        ("offline", _) => "not open",
        (other, _) => other,
    };
    let runs = matches!(state, "running" | "open" | "not open");
    let activity = runs.then(|| activity(session)).flatten();
    activity.unwrap_or_else(|| state.to_owned())
}

fn activity(session: &Value) -> Option<String> {
    let status = &session["programStatus"];
    if session["working"] == true {
        return Some(match status["progress"].as_u64() {
            Some(progress) => format!("working {progress}%"),
            None => "working".to_owned(),
        });
    }
    let activity = match (session["waiting"].as_str()?, status["kind"].as_str()) {
        ("blocked", Some("permission")) => "needs approval",
        ("blocked", Some("question")) => "needs an answer",
        ("blocked", Some("auth")) => "needs sign-in",
        ("blocked", _) => "needs you",
        ("done", _) => "done",
        ("error", _) => "failed",
        _ => return None,
    };
    Some(activity.to_owned())
}

fn offline(session: &Value) -> Option<String> {
    let host = session["hostName"].as_str().unwrap_or("Its computer");
    (session["status"] == "offline").then(|| format!("{host} is offline."))
}

fn with(session: &Value) -> impl Iterator<Item = String> {
    rows(session, "sharedWith").filter_map(|user| user.as_str().map(str::to_owned))
}

/// Only the owner of a session knows with whom it is shared.
fn shared_with(session: &Value, context: &Context) -> String {
    let own = session["isOwner"] == true;
    handles(&with(session).filter(|_| own).collect(), context)
}

fn handles(users: &BTreeSet<String>, context: &Context) -> String {
    let friends = rows(context.latest("friends.snapshot"), "friends");
    let known = users.iter().filter_map(|user| {
        let friend = friends.clone().find(|friend| friend["userId"] == *user)?;
        Some(text(friend, "handle"))
    });
    let known: Vec<_> = known.collect();
    match users.len() - known.len() {
        0 => known.join(", "),
        1 if known.is_empty() => "1 friend".to_owned(),
        unknown if known.is_empty() => format!("{unknown} friends"),
        unknown => format!("{} and {unknown} more", known.join(", ")),
    }
}
