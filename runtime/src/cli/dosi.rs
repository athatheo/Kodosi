//! The commands with which a person or an agent talks to Dosi, and with which Dosi asks the person.

use std::{
    collections::BTreeSet,
    io::{self, Write as _},
    path::PathBuf,
    time::Duration,
};

use serde_json::{Value, json};

use super::{
    arguments::DosiAction,
    link::{Cli, Context, said},
    print_json, print_text,
    render::{countdown, rows, text},
};
use crate::{
    Error, Result,
    dosi::{DosiBody, DosiItem, DosiTone, DosiToolStatus},
};

pub(super) async fn run(action: DosiAction, cli: &mut Cli) -> Result<()> {
    match action {
        DosiAction::Skill => Err(Error::Invalid("unexpected command".to_owned())),
        DosiAction::Search { words } => {
            let command = json!({"type":"dosi.search","words":words});
            cli.run(command, |event, _| found(event, true)).await
        }
        DosiAction::Read { id } => {
            let command = json!({"type":"dosi.read","itemId":id});
            cli.run(command, |event, _| found(event, false)).await
        }
        DosiAction::Say {
            text,
            files,
            timeout,
        } => {
            let files = files.into_iter().map(std::path::absolute);
            let files = files.collect::<io::Result<Vec<_>>>()?;
            say(cli, text.trim(), &files, timeout).await
        }
        DosiAction::Show => show(cli).await,
        DosiAction::Stop => {
            let command = json!({"type":"dosi.stop"});
            cli.run(command, said("Dosi stops.")).await
        }
        DosiAction::Ask {
            question,
            options,
            multiple,
            session,
        } => {
            let token = std::env::var(crate::dosi::TOKEN_VARIABLE).map_err(|_| {
                Error::Invalid(
                    "Only Dosi in the Kodosi app asks with buttons. Ask in your answer.".to_owned(),
                )
            })?;
            let session = session
                .map(|reference| cli.context.session_id(&reference).map(|id| id.to_string()))
                .transpose()?;
            let (options, keys) = choices(options, session.is_some());
            let command = json!({"type":"dosi.ask","token":token,"question":question,"options":options,"keys":keys,"multiple":multiple,"terminal":session});
            let words = "The person sees the question. End your turn. The next message contains the answer.";
            cli.run(command, said(words)).await
        }
    }
}

/// Words of the conversation: the newest matches of a search, or what stands around a message.
fn found(event: &Value, search: bool) -> String {
    const MOST: usize = crate::dosi::SEARCH_LIMIT;
    let now = crate::clock::now_signed_ms();
    let hits = rows(event, "found").map(|hit| {
        let ago = now - hit["at"].as_i64().unwrap_or(now);
        let ago = countdown(u64::try_from(ago).unwrap_or_default());
        let who = if hit["person"] == true {
            "The person"
        } else {
            "Dosi"
        };
        format!(
            "{}  {ago} ago, {who}: {}",
            text(hit, "id"),
            text(hit, "text")
        )
    });
    let mut lines: Vec<_> = hits.collect();
    if lines.is_empty() {
        return "This conversation has no such words. Use fewer words, or other ones.".to_owned();
    }
    if search && lines.len() >= MOST {
        lines.push(format!(
            "(Showing the {MOST} newest matches in retained history; narrow your words to search further.)"
        ));
    }
    lines.join("\n")
}

fn choices(options: Vec<String>, typed: bool) -> (Vec<String>, Vec<String>) {
    let (labels, keys): (Vec<_>, Vec<_>) = options
        .into_iter()
        .map(|option| match option.rsplit_once('=') {
            Some((label, keys)) if typed && !label.trim().is_empty() => {
                (label.trim().to_owned(), keys.trim().to_owned())
            }
            _ => (option.clone(), option),
        })
        .unzip();
    let keys = if labels == keys { Vec::new() } else { keys };
    (labels, keys)
}

async fn say(cli: &mut Cli, text: &str, files: &[PathBuf], seconds: u64) -> Result<()> {
    cli.request(json!({"type":"dosi.send","text":text,"files":files}))
        .await?;
    let mut shown = BTreeSet::new();
    tokio::time::timeout(Duration::from_secs(seconds), async {
        loop {
            let event = cli.next().await?;
            match event["type"].as_str() {
                Some("dosi.item") => {
                    let Ok(item) = serde_json::from_value::<DosiItem>(event["item"].clone()) else {
                        continue;
                    };
                    let mine =
                        matches!(&item.body, DosiBody::Person { text: said, .. } if said == text);
                    if mine || !settled(&item.body) || !shown.insert(item.id.clone()) {
                        continue;
                    }
                    if cli.json {
                        print_json(&event)?;
                    } else if let Some(line) = line(&item.body) {
                        writeln!(io::stdout().lock(), "{line}")?;
                    }
                }
                Some("dosi.snapshot") if answered(&cli.context, text) => return Ok(()),
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| {
        Error::Other(format!(
            "Timed out after {seconds}s. Dosi continues working in Kodosi."
        ))
    })?
}

async fn show(cli: &mut Cli) -> Result<()> {
    let connecting = |context: &Context| {
        let state = &context.latest("dosi.status")["dosi"]["state"];
        state.is_null() || state == "connecting"
    };
    let connected = async {
        while connecting(&cli.context) {
            cli.next().await?;
        }
        Ok::<_, Error>(())
    };
    drop(tokio::time::timeout(Duration::from_secs(10), connected).await);
    let dosi = &cli.context.latest("dosi.snapshot")["dosi"];
    if dosi.is_null() {
        return Err(Error::Other("Dosi is off on this computer.".into()));
    }
    if cli.json {
        // How Dosi is stands in an event of its own. A script reads both here.
        let mut shown = dosi.clone();
        shown["status"] = cli.context.latest("dosi.status")["dosi"].clone();
        return print_json(&shown);
    }
    let items: Vec<DosiItem> = serde_json::from_value(dosi["items"].clone())?;
    let lines: Vec<_> = items.iter().filter_map(|item| line(&item.body)).collect();
    if lines.is_empty() {
        return print_text("Dosi's conversation is empty.");
    }
    print_text(&lines.join("\n"))
}

/// Whether Dosi is done with the message. The host tells the state before the conversation.
fn answered(told: &Context, text: &str) -> bool {
    let state = &told.latest("dosi.status")["dosi"]["state"];
    let snapshot = &told.latest("dosi.snapshot")["dosi"];
    matches!(state.as_str(), Some("idle" | "unavailable"))
        && !rows(snapshot, "queued").any(|waiting| waiting["text"] == text)
}

const fn settled(body: &DosiBody) -> bool {
    !matches!(
        body,
        DosiBody::Text { live: true, .. }
            | DosiBody::Reasoning { live: true, .. }
            | DosiBody::Tool {
                status: DosiToolStatus::Running,
                ..
            }
    )
}

fn line(body: &DosiBody) -> Option<String> {
    Some(match body {
        DosiBody::Person {
            text,
            from_note,
            attachments,
        } => {
            let asked = from_note.as_ref().map(|note| note.plain(text));
            let words =
                crate::dosi::DosiAttachment::words(asked.as_ref().unwrap_or(text), attachments);
            format!("You: {words}")
        }
        DosiBody::Text { text, .. } => format!("Dosi: {text}"),
        DosiBody::Tool { status, .. } => {
            let failed = if *status == DosiToolStatus::Failed {
                " (failed)"
            } else {
                ""
            };
            format!("  · {}{failed}", body.deed()?)
        }
        DosiBody::Question {
            question,
            options,
            answer,
            ..
        } => match answer {
            Some(answer) if !answer.is_empty() => format!(
                "Dosi asks: {question} [{}] Answer: {}",
                options.join(" / "),
                answer.join(", ")
            ),
            _ => format!("Dosi asks: {question} [{}]", options.join(" / ")),
        },
        DosiBody::Notice { tone, text } => match (tone, text) {
            (DosiTone::Stopped, _) => "(Stopped)".to_owned(),
            (DosiTone::Fresh, _) => {
                "(After a long silence, Dosi's agent starts fresh here.)".to_owned()
            }
            (DosiTone::SignIn, Some(reason)) => format!("(Sign in to the agent: {reason})"),
            (DosiTone::Unsent, Some(reason)) => format!("({reason})"),
            (_, Some(reason)) => format!("(Failed: {reason})"),
            (_, None) => "(Failed)".to_owned(),
        },
        DosiBody::Reasoning { .. } => return None,
    })
}
