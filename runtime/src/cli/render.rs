use super::Context;
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn status(context: &Context) -> String {
    format!("{}\n{}", account(context), sessions(context))
}

pub(super) fn sessions(context: &Context) -> String {
    let listed = context
        .sessions
        .iter()
        .filter(|session| session["hidden"] != true)
        .collect::<Vec<_>>();
    if listed.is_empty() {
        return "No sessions. Start one: kodosi session start".to_owned();
    }
    let mut rows = vec![["NAME", "WHERE", "STATE", "SHARED WITH", "ID"].map(str::to_owned)];
    rows.extend(listed.into_iter().map(|session| {
        [
            text(session, "name"),
            place(session),
            state(session),
            names(&users(session), &context.friends),
            short(session, "id"),
        ]
    }));
    table(&rows)
}

pub(super) fn session(session: &Value, context: &Context) -> String {
    let mut rows = vec![
        ["Name".to_owned(), text(session, "name")],
        ["Where".to_owned(), place(session)],
        ["State".to_owned(), state(session)],
        ["Message".to_owned(), text(session, "activity")],
        ["Note".to_owned(), text(session, "programNote")],
        ["Folder".to_owned(), text(session, "workingDir")],
        ["Project".to_owned(), text(session, "projectName")],
        [
            "Shared with".to_owned(),
            names(&users(session), &context.friends),
        ],
        ["ID".to_owned(), text(session, "id")],
    ];
    rows.retain(|row| !row[1].is_empty());
    table(&rows)
}

pub(super) fn sharing(session: &Value, users: &BTreeSet<String>, friends: &[Value]) -> String {
    let name = text(session, "name");
    if users.is_empty() {
        format!("{name} is shared with nobody.")
    } else {
        format!("{name} is shared with {}.", names(users, friends))
    }
}

pub(super) fn link_code(event: &Value, picture: bool) -> String {
    let waiting = "Waiting for approval. Press Ctrl-C to stop waiting.";
    if !event["code"].is_string() {
        return waiting.to_owned();
    }
    let typed = format!(
        "this code on a device that you already approved\n(choose Approve in the app there, or run `kodosi devices approve <code>`):\n\n    {}\n\n{waiting}",
        text(event, "code")
    );
    qr(&event["qr"]).filter(|_| picture).map_or_else(
        || format!("Type {typed}"),
        |code| {
            format!(
                "Scan this code with Kodosi on a phone that you already approved\n(Settings, Add a device, Scan the code):\n\n{code}\nOr type {typed}"
            )
        },
    )
}

pub(super) fn add_code(event: &Value) -> String {
    format!(
        "On the new phone, open Kodosi and sign in. Then choose Scan the code on your computer,\nand scan this code:\n\n{}\nWaiting for the phone. Press Ctrl-C to stop; the code then stops working.",
        qr(&event["qr"]).unwrap_or_default()
    )
}

fn qr(rows: &Value) -> Option<String> {
    const QUIET: usize = 4;
    let rows: Vec<&[u8]> = rows
        .as_array()?
        .iter()
        .filter_map(|row| row.as_str().map(str::as_bytes))
        .collect();
    let dark = |x: usize, y: usize| {
        y.checked_sub(QUIET)
            .and_then(|y| rows.get(y))
            .zip(x.checked_sub(QUIET))
            .and_then(|(row, x)| row.get(x))
            == Some(&b'1')
    };
    let side = rows.len() + 2 * QUIET;
    let mut code = String::new();
    for y in (0..side).step_by(2) {
        code.push_str("    \x1b[38;5;16;48;5;231m");
        code.extend((0..side).map(|x| match (dark(x, y), dark(x, y + 1)) {
            (true, true) => '█',
            (true, false) => '▀',
            (false, true) => '▄',
            (false, false) => ' ',
        }));
        code.push_str("\x1b[0m\n");
    }
    (!rows.is_empty()).then_some(code)
}

pub(super) fn result(event: &Value, context: &Context) -> String {
    let latest = |kind: &str| context.latest.get(kind).cloned().unwrap_or_default();
    match (
        event["type"].as_str().unwrap_or_default(),
        event["operation"].as_str().unwrap_or_default(),
    ) {
        ("auth.result", "auth.logout") => "Signed out.".to_owned(),
        ("auth.result", "auth.deleteAccount") => "The account is deleted.".to_owned(),
        ("auth.result", _) => account(context),
        ("devices.result", "devices.recovery.create") => format!(
            "{}\nKeep this key in a safe place. It approves a new device when you have no other approved device. Kodosi does not show it again.",
            text(event, "key")
        ),
        ("devices.result", "devices.link.approve") => format!(
            "{} is approved.",
            text(&latest("devices.link.resolved"), "deviceLabel")
        ),
        ("devices.result", "devices.link.cancelSelf") => "The request is cancelled.".to_owned(),
        ("devices.result", _) => devices(
            &latest("devices.list"),
            &latest("devices.hosts"),
            &latest("power.state"),
        ),
        ("power.result", "power.sleep") => "The computer goes to sleep.".to_owned(),
        ("friends.result" | "project.result", _) if unapproved(context) => account(context),
        ("friends.result", "friends.invite") => text(event, "text"),
        ("friends.result", "friends.befriend") => {
            let done = if event["befriended"] == "accepted" {
                "You accepted their friend request."
            } else {
                "Your friend request is sent."
            };
            format!("{done}\n{}", friends(&latest("friends.snapshot")))
        }
        ("friends.result", _) => friends(&latest("friends.snapshot")),
        ("project.result", "project.show") => {
            "The Kodosi app shows the project when it is open.".to_owned()
        }
        ("project.result", _) | ("power.result", "power.keepAwake") => "Done.".to_owned(),
        ("session.result", _) => session_result(event, context),
        ("meeting.result", "meeting.control") => super::meeting::report(&event["report"]),
        ("provider.result", "provider.agents") => agents(&event["result"]),
        ("provider.result", "provider.agentModels") => agent_models(&event["result"]),
        ("provider.result", "provider.usage") => usage(&event["result"], crate::identity::now_ms()),
        ("dosi.result", "dosi.stop") => "Dosi stops.".to_owned(),
        ("dosi.result", "dosi.search") => found(&event["found"], true),
        ("dosi.result", "dosi.read") => found(&event["found"], false),
        ("dosi.result", "dosi.ask") => {
            "The person sees the question. End your turn; the answer comes as the next message."
                .to_owned()
        }
        _ => serde_json::to_string_pretty(event).unwrap_or_default(),
    }
}

pub(super) fn keeps_awake(state: &Value) -> String {
    match state["keepAwake"].as_str() {
        Some("always") => {
            "This computer stays awake while it is plugged in. On its battery, it stays awake while an agent works."
        }
        Some("never") => "This computer can go to sleep while an agent works.",
        _ => "This computer stays awake while an agent works.",
    }
    .to_owned()
}

fn unapproved(context: &Context) -> bool {
    context
        .account
        .as_ref()
        .is_some_and(|account| account["enrolled"] == false)
}

fn account(context: &Context) -> String {
    let Some(account) = &context.account else {
        return context.restoring.as_ref().map_or_else(
            || "Not signed in. Sessions on this computer work without an account.\nSign in to use them from your other devices and to share them: kodosi auth login".to_owned(),
            restoring,
        );
    };
    let name = text(account, "displayName");
    let mut signed_in = if name.is_empty() {
        "Signed in.".to_owned()
    } else {
        format!("Signed in as {name}.")
    };
    if let Some(kept) = kept(account) {
        signed_in = format!("{signed_in}\n{kept}");
    }
    if unapproved(context) {
        format!(
            "{signed_in}\nThis device is not approved. Run `kodosi devices link`, `kodosi devices recover`, or `kodosi devices reset` to start fresh."
        )
    } else {
        signed_in
    }
}

fn restoring(event: &Value) -> String {
    match event["reason"].as_str() {
        Some("offline") => "Kodosi signs in again when it reaches the server.".to_owned(),
        Some("updateRequired") => {
            "Signing in again needs a newer Kodosi. Update Kodosi.".to_owned()
        }
        Some("unreadable") => match event["credentialStore"].as_str() {
            Some("keychain") => format!(
                "Kodosi cannot open the {KEYCHAIN}, where it keeps your sign-in.\nUnlock the {KEYCHAIN}, or open Kodosi in your desktop session."
            ),
            Some(_) => format!(
                "Kodosi cannot read your sign-in in {}.",
                text(event, "credentialFolder")
            ),
            None => "Kodosi cannot read your saved sign-in.".to_owned(),
        },
        _ => "Kodosi signs in again when the Kodosi server answers.".to_owned(),
    }
}

const KEYCHAIN: &str = if cfg!(target_os = "linux") {
    "keychain"
} else {
    "Keychain"
};

fn kept(account: &Value) -> Option<String> {
    let folder = text(account, "credentialFolder");
    Some(match account["credentialStore"].as_str()? {
        "keychain" if cfg!(target_os = "linux") => {
            "Kodosi keeps your sign-in in the keychain (Secret Service).".to_owned()
        }
        "keychain" => "Kodosi keeps your sign-in in the Keychain.".to_owned(),
        "protectedFile" => {
            format!(
                "Kodosi keeps your sign-in in files that Windows protects for you, in {folder}."
            )
        }
        "privateFile" => format!("Kodosi keeps your sign-in in private files in {folder}."),
        _ => return None,
    })
}

fn session_result(event: &Value, context: &Context) -> String {
    match event["operation"].as_str().unwrap_or_default() {
        "session.create" => {
            let id = text(event, "sessionId");
            let name = context
                .sessions
                .iter()
                .find(|session| session["id"] == id.as_str())
                .map_or_else(|| "the session".to_owned(), |session| text(session, "name"));
            let reference = crate::protocol::short_id(&id);
            format!("Started {name} ({reference}). Open it: kodosi session attach {reference}")
        }
        "session.run" => "The agent is starting in the session.".to_owned(),
        "session.input" => "Sent to the terminal.".to_owned(),
        "session.message" => "Kodosi gave the message to the agent.".to_owned(),
        "session.read" => text(event, "text"),
        "session.show" => "The Kodosi app shows the session when it is open.".to_owned(),
        "session.close" => event["text"]
            .as_str()
            .unwrap_or("The session is closed.")
            .to_owned(),
        "session.leave" => "You left the session.".to_owned(),
        _ => "Done.".to_owned(),
    }
}

fn label(agent: &str) -> &'static str {
    crate::agents::Agent::named(agent).map_or("Agent", crate::agents::Agent::label)
}

fn pick<'a>(result: &'a Value, agent: &str) -> &'a Value {
    result["choice"]["picks"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|pick| pick["agent"] == agent)
        .unwrap_or_default()
}

fn chosen(pick: &Value) -> String {
    [
        "account",
        "model",
        "effort",
        "context",
        "permissions",
        "output",
    ]
    .into_iter()
    .filter_map(|key| pick[key].as_str())
    .chain((pick["fast"] == true).then_some("fast"))
    .chain((pick["chat"] == true).then_some("opens in chat"))
    .collect::<Vec<_>>()
    .join(", ")
}

fn agents(result: &Value) -> String {
    let mut lines = Vec::new();
    for info in result["agents"].as_array().into_iter().flatten() {
        let agent = text(info, "agent");
        if info["installed"] != true {
            lines.push(format!(
                "{agent}  {}: not installed. Install: {}",
                label(&agent),
                text(info, "install")
            ));
            continue;
        }
        let accounts = info["accounts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|account| {
                account["identity"].as_str().map_or_else(
                    || text(account, "name"),
                    |identity| format!("{} ({identity})", text(account, "name")),
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let modes = ["permissions", "outputs"]
            .into_iter()
            .filter_map(|key| {
                let values = info[key].as_array()?.iter().filter_map(Value::as_str);
                let values = values.collect::<Vec<_>>().join(", ");
                (!values.is_empty()).then(|| format!("; {key} {values}"))
            })
            .chain((info["fast"] == true).then(|| "; fast on, off".to_owned()))
            .collect::<String>();
        let last = chosen(pick(result, &agent));
        lines.push(format!(
            "{agent}  {}: accounts {accounts}{modes}{}",
            label(&agent),
            if last.is_empty() {
                String::new()
            } else {
                format!("; last choice {last}")
            }
        ));
    }
    lines.join("\n")
}

fn agent_models(result: &Value) -> String {
    let named = |model: &Value| {
        let id = text(model, "id");
        let name = text(model, "label");
        if name == id {
            id
        } else {
            format!("{id} ({name})")
        }
    };
    let detail = |model: &Value| {
        let efforts = model["efforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        let contexts = model["contexts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|context| {
                let more = if context["costsMore"] == true {
                    ", costs more"
                } else {
                    ""
                };
                format!("{} ({}{more})", text(context, "id"), text(context, "label"))
            })
            .collect::<Vec<_>>();
        [
            (!efforts.is_empty()).then(|| format!("efforts {}", efforts.join(", "))),
            (!contexts.is_empty()).then(|| format!("context windows {}", contexts.join(", "))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("; ")
    };
    let models = result["models"].as_array().map_or(&[][..], Vec::as_slice);
    let efforts = result["efforts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|effort| text(effort, "id"))
        .collect::<Vec<_>>();
    let list = |items: Vec<String>| {
        if items.is_empty() {
            "none".to_owned()
        } else {
            items.join(", ")
        }
    };
    let models = if models.iter().any(|model| !detail(model).is_empty()) {
        models
            .iter()
            .map(|model| match detail(model) {
                detail if detail.is_empty() => format!("\n  {}", named(model)),
                detail => format!("\n  {}: {detail}", named(model)),
            })
            .collect::<String>()
    } else {
        list(models.iter().map(named).collect())
    };
    format!("Models: {models}\nEfforts: {}", list(efforts))
}

fn usage(result: &Value, now_ms: u64) -> String {
    let lines = result["accounts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|account| {
            let limits = account["limits"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|limit| {
                    let level = match limit["level"].as_str() {
                        Some("near") => Some("near the limit".to_owned()),
                        Some("reached") => Some("limit reached".to_owned()),
                        _ => None,
                    };
                    let reset = limit["resetsAtMs"]
                        .as_u64()
                        .and_then(|resets| resets.checked_sub(now_ms))
                        .filter(|left| *left > 0)
                        .map(|left| format!("resets in {}", countdown(left)));
                    let notes = level.into_iter().chain(reset).collect::<Vec<_>>();
                    let notes = if notes.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", notes.join(", "))
                    };
                    format!("{} {}%{notes}", window(limit), limit["used"])
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{}  {}: {limits}",
                text(account, "agent"),
                text(account, "account")
            )
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        "No signed-in account reports plan limits.".to_owned()
    } else {
        lines.join("\n")
    }
}

fn found(found: &Value, search: bool) -> String {
    let now = i64::try_from(crate::identity::now_ms()).unwrap_or(i64::MAX);
    let mut lines = found
        .as_array()
        .into_iter()
        .flatten()
        .map(|hit| {
            let ago = u64::try_from(now - hit["at"].as_i64().unwrap_or(now)).unwrap_or_default();
            let who = if hit["person"] == true {
                "The person"
            } else {
                "Dosi"
            };
            format!(
                "{}  {} ago, {who}: {}",
                text(hit, "id"),
                countdown(ago),
                text(hit, "text")
            )
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return "This conversation has no such words. Use fewer words, or other ones.".to_owned();
    }
    if search && lines.len() >= crate::dosi::SEARCH_LIMIT {
        lines.push(format!(
            "(Showing the {} newest matches in retained history; narrow your words to search further.)",
            crate::dosi::SEARCH_LIMIT
        ));
    }
    lines.join("\n")
}

fn countdown(left_ms: u64) -> String {
    const MINUTE_MS: u64 = 60_000;
    let minutes = left_ms.div_ceil(MINUTE_MS);
    if minutes >= 24 * 60 {
        let hours = left_ms.div_ceil(60 * MINUTE_MS);
        match (hours / 24, hours % 24) {
            (days, 0) => format!("{days}d"),
            (days, hours) => format!("{days}d {hours}h"),
        }
    } else if minutes >= 60 {
        match (minutes / 60, minutes % 60) {
            (hours, 0) => format!("{hours}h"),
            (hours, minutes) => format!("{hours}h {minutes}m"),
        }
    } else {
        format!("{minutes}m")
    }
}

fn window(limit: &Value) -> String {
    let scope = limit["scope"].as_str();
    let period = match limit["minutes"].as_u64() {
        None => return scope.unwrap_or("month").to_owned(),
        Some(1440) => "day".to_owned(),
        Some(10080) => "week".to_owned(),
        Some(m) if m % 1440 == 0 => format!("{}d", m / 1440),
        Some(m) if m % 60 == 0 => format!("{}h", m / 60),
        Some(m) => format!("{m}m"),
    };
    match scope {
        Some(name) => format!("{name} · {period}"),
        None => period,
    }
}

fn devices(event: &Value, hosts: &Value, power: &Value) -> String {
    let computer = |device: &Value| {
        power["computers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|computer| computer["deviceId"] == device["deviceId"])
    };
    let wake = |device: &Value| {
        computer(device).map_or_else(String::new, |computer| {
            let words = if computer["problem"].is_string() {
                "problem"
            } else {
                "note"
            };
            text(computer, words)
        })
    };
    let awake = |device: &Value| {
        computer(device).map_or_else(String::new, |computer| text(computer, "keepAwake"))
    };
    let online = |device: &Value| {
        hosts["deviceIds"]
            .as_array()
            .is_some_and(|online| online.contains(&device["deviceId"]))
    };
    let away = |device: &Value| {
        computer(device).map_or_else(String::new, |computer| text(computer, "away"))
    };
    let mut lines = Vec::new();
    if event["localDeviceEnrolled"] == true {
        lines.push("This device is approved.".to_owned());
    } else {
        lines.push(format!(
            "This device is not approved. {}",
            text(event, "notice")
        ));
        lines.push(
            "Run `kodosi devices link`, `kodosi devices recover`, or `kodosi devices reset` to start fresh.".to_owned(),
        );
    }
    let now = i64::try_from(crate::identity::now_ms()).unwrap_or(i64::MAX);
    if let Some(reset) = reset(event, now) {
        lines.push(reset);
    }
    let rows = event["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|device| {
            [
                text(device, "label"),
                if device["deviceId"] == event["selfDeviceId"] {
                    "this device".to_owned()
                } else if device["recoveryKey"] == true {
                    "recovery key".to_owned()
                } else if online(device) {
                    "online".to_owned()
                } else {
                    away(device)
                },
                short(device, "deviceId"),
                awake(device),
                wake(device),
            ]
        })
        .collect::<Vec<_>>();
    if !rows.is_empty() {
        let mut all = vec![["DEVICE", "", "ID", "STAY AWAKE", "WAKE"].map(str::to_owned)];
        all.extend(rows);
        lines.push(table(&all));
    }
    lines.join("\n")
}

fn reset(event: &Value, now: i64) -> Option<String> {
    let reset = event.get("reset").filter(|reset| reset.is_object())?;
    let left = reset["readyAtMs"]
        .as_i64()
        .unwrap_or_default()
        .saturating_sub(now);
    let minutes = left.saturating_add(59_999) / 60_000;
    let when = match minutes {
        ..=0 => "now".to_owned(),
        1..60 => format!("in {minutes} min"),
        _ => format!("in {} h", (minutes + 59) / 60),
    };
    Some(if reset["thisDevice"] == true {
        format!(
            "This device can start fresh {when}: run `kodosi devices reset` then. An approved device can stop it. With one of your devices, approve this device instead: run `kodosi devices link`."
        )
    } else {
        format!(
            "\"{}\" asked to start fresh. If nobody stops it, it can start fresh {when}, and every device of yours loses access.\nRun `kodosi devices reset-stop` to stop it.",
            text(reset, "deviceLabel")
        )
    })
}

fn friends(event: &Value) -> String {
    let list = |key: &str| event[key].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    let rows = list("friends")
        .iter()
        .map(|friend| {
            let state = if friend["inviteNeeded"] == true {
                format!(
                    "identity changed: kodosi friends verify {} <their invite>",
                    text(friend, "handle")
                )
            } else if friend["identityState"] == "changed" {
                format!(
                    "identity changed: kodosi friends trust {}",
                    text(friend, "handle")
                )
            } else if friend["verified"] == true {
                "verified".to_owned()
            } else {
                "not verified".to_owned()
            };
            [text(friend, "handle"), text(friend, "displayName"), state]
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        lines.push("No friends. Add one: kodosi friends add <username or invite>".to_owned());
    } else {
        let mut all = vec![["FRIEND", "NAME", "STATE"].map(str::to_owned)];
        all.extend(rows);
        lines.push(table(&all));
    }
    for (key, title, hint) in [
        ("incoming", "Requests to you", "kodosi friends accept"),
        ("outgoing", "Requests from you", "kodosi friends cancel"),
        ("blocked", "Blocked", "kodosi friends unblock"),
    ] {
        let handles = list(key)
            .iter()
            .map(|request| text(request, "handle"))
            .collect::<Vec<_>>();
        if !handles.is_empty() {
            lines.push(format!(
                "{title}: {} ({hint} <username>)",
                handles.join(", ")
            ));
        }
    }
    lines.join("\n")
}

pub(super) fn projects(event: &Value) -> String {
    let list = |key: &str| event[key].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    let rows = list("projects")
        .iter()
        .map(|project| {
            let unread = if project["unread"] == true {
                "new messages"
            } else {
                ""
            };
            [
                text(project, "name"),
                unread.to_owned(),
                short(project, "id"),
            ]
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        lines.push("No projects. Make one: kodosi project create <name>".to_owned());
    } else {
        let mut all = vec![["PROJECT", "", "ID"].map(str::to_owned)];
        all.extend(rows);
        lines.push(table(&all));
    }
    for invitation in list("invitations") {
        lines.push(format!(
            "{} invited you to {}: kodosi project accept \"{}\"",
            text(&invitation, "inviterName"),
            text(&invitation, "projectName"),
            text(&invitation, "projectName")
        ));
    }
    lines.join("\n")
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

pub(super) fn state(session: &Value) -> String {
    let state = if session["kind"] == "local" {
        text(session, "status")
    } else {
        match (
            session["connectionState"].as_str().unwrap_or_default(),
            session["status"].as_str().unwrap_or_default(),
        ) {
            (_, "offline") => "computer offline".to_owned(),
            ("connected", "reconnecting") => "reconnecting".to_owned(),
            ("connected", _) => "open".to_owned(),
            ("offline", _) => "not open".to_owned(),
            (other, _) => other.to_owned(),
        }
    };
    if matches!(state.as_str(), "running" | "open" | "not open")
        && let Some(activity) = activity(session)
    {
        return activity;
    }
    state
}

pub(super) fn offline(session: &Value) -> Option<String> {
    (session["status"] == "offline").then(|| {
        session["hostName"].as_str().map_or_else(
            || "Its computer is offline.".to_owned(),
            |host| format!("{host} is offline."),
        )
    })
}

fn activity(session: &Value) -> Option<String> {
    let status = &session["programStatus"];
    if session["working"] == true {
        return Some(status["progress"].as_u64().map_or_else(
            || "working".to_owned(),
            |progress| format!("working {progress}%"),
        ));
    }
    Some(
        match (session["waiting"].as_str()?, status["kind"].as_str()) {
            ("blocked", Some("permission")) => "needs approval",
            ("blocked", Some("question")) => "needs an answer",
            ("blocked", Some("auth")) => "needs sign-in",
            ("blocked", _) => "needs you",
            ("done", _) => "done",
            ("error", _) => "failed",
            _ => return None,
        }
        .to_owned(),
    )
}

fn users(session: &Value) -> BTreeSet<String> {
    if session["isOwner"] != true {
        return BTreeSet::new();
    }
    session["sharedWith"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|user| user.as_str().map(str::to_owned))
        .collect()
}

fn names(users: &BTreeSet<String>, friends: &[Value]) -> String {
    let known = users
        .iter()
        .filter_map(|user| {
            friends
                .iter()
                .find(|friend| friend["userId"] == user.as_str())
        })
        .map(|friend| text(friend, "handle"))
        .collect::<Vec<_>>();
    match users.len() - known.len() {
        0 => known.join(", "),
        1 if known.is_empty() => "1 friend".to_owned(),
        unknown if known.is_empty() => format!("{unknown} friends"),
        unknown => format!("{} and {unknown} more", known.join(", ")),
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn short(value: &Value, key: &str) -> String {
    crate::protocol::short_id(value[key].as_str().unwrap_or_default()).to_owned()
}

fn table<const N: usize>(rows: &[[String; N]]) -> String {
    let widths: [usize; N] = std::array::from_fn(|column| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .max()
            .unwrap_or(0)
    });
    rows.iter()
        .map(|row| {
            row.iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect::<Vec<_>>()
                .join("  ")
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
