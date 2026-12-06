use std::{
    collections::BTreeSet,
    io::{self, Write as _},
    time::Duration,
};

use serde_json::{Value, json};

use super::{Context, DosiAction, output, print_json, print_text, render, request};
use crate::{
    Error, Result,
    dosi::{DosiBody, DosiItem, DosiMemoryLine, DosiTone, DosiToolStatus},
    local_host,
};

pub(super) async fn run(
    action: DosiAction,
    client: &mut local_host::Client,
    context: &mut Context,
    json_output: bool,
) -> Result<()> {
    let own = || {
        std::env::var(crate::dosi::TOKEN_VARIABLE)
            .map_err(|_| Error::Invalid("Only Dosi in the Kodosi app has a memory.".to_owned()))
    };
    let command = match action {
        DosiAction::Skill => return Err(Error::Invalid("unexpected command".to_owned())),
        DosiAction::Memory => return memory(context, json_output),
        DosiAction::Remember { text, limit } => {
            json!({"type":"dosi.remember","token":own()?,"text":text,"limit":limit})
        }
        DosiAction::Forget { line } => json!({"type":"dosi.forget","token":own()?,"line":line}),
        DosiAction::Search { words } => json!({"type":"dosi.search","words":words}),
        DosiAction::Read { id } => json!({"type":"dosi.read","itemId":id}),
        DosiAction::Say {
            text,
            files,
            timeout,
        } => {
            let files = files
                .into_iter()
                .map(std::path::absolute)
                .collect::<io::Result<Vec<_>>>()?;
            return say(client, context, &text, &files, timeout, json_output).await;
        }
        DosiAction::Show => return show(client, context, json_output).await,
        DosiAction::Stop => json!({"type":"dosi.stop"}),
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
                .map(|reference| context.session_id(&reference).map(|id| id.to_string()))
                .transpose()?;
            let (options, keys) = choices(options, session.is_some());
            json!({"type":"dosi.ask","token":token,"question":question,"options":options,"keys":keys,"multiple":multiple,"terminal":session})
        }
    };
    let event = request(client, context, command, json_output).await?;
    output(&event, json_output, &render::result(&event, context))
}

fn memory(context: &Context, json_output: bool) -> Result<()> {
    let lines = context
        .latest
        .get("dosi.snapshot")
        .map(|event| event["dosi"]["memory"].clone())
        .ok_or_else(|| Error::Other("Dosi is off on this computer.".into()))?;
    if json_output {
        return print_json(&lines);
    }
    let lines: Vec<DosiMemoryLine> = serde_json::from_value(lines)?;
    if lines.is_empty() {
        return print_text("Dosi keeps no lines about you.");
    }
    let text = lines
        .iter()
        .map(|line| {
            let id = &line.id[line.id.len().saturating_sub(6)..];
            let kind = if line.limit { "  limit" } else { "" };
            format!("{id}{kind}  {}", line.text)
        })
        .collect::<Vec<_>>()
        .join("\n");
    print_text(&text)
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

async fn say(
    client: &mut local_host::Client,
    context: &mut Context,
    text: &str,
    files: &[std::path::PathBuf],
    seconds: u64,
    json_output: bool,
) -> Result<()> {
    let text = text.trim();
    request(
        client,
        context,
        json!({"type":"dosi.send","text":text,"files":files}),
        false,
    )
    .await?;
    let mut shown = BTreeSet::new();
    tokio::time::timeout(Duration::from_secs(seconds), async {
        loop {
            let frame = client.next().await?;
            let Some(event) = frame.get("event") else {
                continue;
            };
            if !context.observe(event) {
                continue;
            }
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
                    if json_output {
                        print_json(event)?;
                    } else if let Some(line) = line(&item.body) {
                        writeln!(io::stdout().lock(), "{line}")?;
                    }
                }
                Some("dosi.snapshot") if answered(&event["dosi"], text) => return Ok(()),
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| {
        Error::Other("Dosi goes on working in Kodosi; this command stopped waiting.".into())
    })?
}

async fn show(
    client: &mut local_host::Client,
    context: &mut Context,
    json_output: bool,
) -> Result<()> {
    let connecting = |context: &Context| {
        context
            .latest
            .get("dosi.snapshot")
            .is_none_or(|event| event["dosi"]["state"] == "connecting")
    };
    if connecting(context) {
        drop(
            tokio::time::timeout(Duration::from_secs(10), async {
                while connecting(context) {
                    let frame = client.next().await?;
                    if let Some(event) = frame.get("event") {
                        context.observe(event);
                    }
                }
                Ok::<_, Error>(())
            })
            .await,
        );
    }
    let snapshot = context
        .latest
        .get("dosi.snapshot")
        .map(|event| event["dosi"].clone())
        .ok_or_else(|| Error::Other("Dosi is off on this computer.".into()))?;
    if json_output {
        return print_json(&snapshot);
    }
    let items: Vec<DosiItem> = serde_json::from_value(snapshot["items"].clone())?;
    let lines = items
        .iter()
        .filter_map(|item| line(&item.body))
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return print_text("Dosi's conversation is empty.");
    }
    print_text(&lines.join("\n"))
}

fn answered(snapshot: &Value, text: &str) -> bool {
    matches!(snapshot["state"].as_str(), Some("idle" | "unavailable"))
        && !snapshot["queued"]
            .as_array()
            .is_some_and(|queued| queued.iter().any(|waiting| waiting["text"] == text))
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
        DosiBody::Person { text, attachments } => format!(
            "You: {}",
            crate::dosi::DosiAttachment::words(text, attachments)
        ),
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
            (_, Some(reason)) => format!("(Failed: {reason})"),
            (_, None) => "(Failed)".to_owned(),
        },
        DosiBody::Reasoning { .. } => return None,
    })
}
