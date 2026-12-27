//! The commands for the devices of the account and the power of its computers.

use std::{
    io::{self, IsTerminal as _, Write as _},
    time::Duration,
};

use serde_json::{Value, json};

use super::{
    account::{account, untrusted},
    arguments::DeviceAction,
    link::{Cli, Context, only, referred, said},
    print_json, print_text,
    render::{rows, short, text, titled},
};
use crate::{
    Error, Result,
    protocol::{AccountState, AccountStep},
};

const WAKE_LIMIT: Duration = Duration::from_mins(2);
const CHECK_WAKE_LIMIT: Duration = Duration::from_mins(4);
const CODE_LIMIT: Duration = Duration::from_mins(11);

pub(super) async fn run(action: DeviceAction, cli: &mut Cli) -> Result<()> {
    let command = match action {
        DeviceAction::List => {
            cli.request(json!({"type":"devices.refresh"})).await?;
            // Which computers are online and stay awake stands in an event of its own. A script reads both here.
            let mut devices = cli.context.latest("devices.list").clone();
            devices["computers"] = cli.context.latest("power.state")["computers"].clone();
            return cli.show(&devices, &listed(&cli.context));
        }
        DeviceAction::Link { code } => return link(cli, code).await,
        DeviceAction::Add => return add(cli).await,
        DeviceAction::CancelLink => {
            let command = json!({"type":"devices.link.cancelSelf"});
            return cli.run(command, said("The request is cancelled.")).await;
        }
        DeviceAction::Approve { code } => {
            let command = json!({"type":"devices.link.approve","code":code});
            let words =
                |event: &Value, _: &Context| format!("{} is approved.", text(event, "deviceLabel"));
            return cli.run(command, words).await;
        }
        DeviceAction::Revoke { device } => {
            json!({"type":"devices.revoke","deviceId":id(cli, &device, "device").await?})
        }
        DeviceAction::Sleep { computer: name } => {
            let computer = computer(cli, &name).await?;
            let power = computer.as_deref().and_then(|id| power(&cli.context, id));
            if let Some(warning) = power.and_then(|power| power["sleepWarning"].as_str()) {
                drop(writeln!(io::stderr().lock(), "{warning}"));
            }
            let command = json!({"type":"power.sleep","computer":computer});
            return cli.run(command, said("The computer goes to sleep.")).await;
        }
        DeviceAction::Wake { computer } => return wake(cli, &computer, false).await,
        DeviceAction::CheckWake { computer } => return wake(cli, &computer, true).await,
        DeviceAction::KeepAwake { when: None, .. } => {
            let state = cli.context.latest("power.state");
            return cli.show(state, stays_awake(state));
        }
        DeviceAction::KeepAwake {
            when: Some(when),
            computer: name,
        } => {
            let computer = match name {
                Some(name) => computer(cli, &name).await?,
                None => None,
            };
            let command = json!({"type":"power.keepAwake","keepAwake":when,"computer":computer});
            return cli.run(command, said("Done.")).await;
        }
        DeviceAction::Reset => json!({"type":"devices.reset"}),
        DeviceAction::ResetStop => {
            cli.request(json!({"type":"devices.refresh"})).await?;
            let own = &cli.context.latest("account.state")["reset"]["resetId"];
            let other = &cli.context.latest("devices.list")["reset"]["resetId"];
            let reset = own.as_str().or(other.as_str());
            let reset = reset
                .ok_or_else(|| Error::Invalid("No device asked to start fresh.".to_owned()))?;
            json!({"type":"devices.reset.cancel","resetId":reset})
        }
        DeviceAction::RecoveryKey => {
            let command = json!({"type":"devices.recovery.create"});
            let words = |event: &Value, _: &Context| {
                format!(
                    "{}\nKeep this key in a safe place. It approves a new device when you have no other approved device. Kodosi does not show it again.",
                    text(event, "key")
                )
            };
            return cli.run(command, words).await;
        }
        DeviceAction::Recover => json!({"type":"devices.recovery.use","key":recovery_key()?}),
    };
    cli.run(command, |_, context| listed(context)).await
}

/// The device that a person names, from the list that the host has, else from a new one.
pub(super) async fn id(cli: &mut Cli, reference: &str, kind: &str) -> Result<String> {
    let found = |context: &Context| {
        let devices = rows(context.latest("devices.list"), "devices");
        let matches = referred(devices, ("deviceId", "label"), reference);
        only(&matches, kind, reference, "kodosi devices list").map(str::to_owned)
    };
    if let Ok(found) = found(&cli.context) {
        return Ok(found);
    }
    cli.request(json!({"type":"devices.refresh"})).await?;
    found(&cli.context)
}

/// Another computer that a person names, or nothing when it is this one.
pub(super) async fn computer(cli: &mut Cli, reference: &str) -> Result<Option<String>> {
    let id = id(cli, reference, "computer").await?;
    if account(&cli.context).device_id.as_ref() == Some(&id) {
        return Ok(None);
    }
    if online(&cli.context, &id) {
        Ok(Some(id))
    } else {
        Err(Error::Invalid(format!(
            "\"{reference}\" is not online. Open Kodosi or run `kodosi host` there."
        )))
    }
}

fn online(context: &Context, id: &str) -> bool {
    power(context, id).is_some_and(|computer| computer["online"] == true)
}

fn power<'a>(context: &'a Context, id: &str) -> Option<&'a Value> {
    computer_in(context.latest("power.state"), id)
}

fn computer_in<'a>(power: &'a Value, id: &str) -> Option<&'a Value> {
    rows(power, "computers").find(|computer| computer["deviceId"] == *id)
}

async fn link(cli: &mut Cli, code: Option<String>) -> Result<()> {
    cli.request(json!({"type":"devices.link.startSelf","code":code}))
        .await?;
    let state = cli.context.latest("account.state").clone();
    cli.show(&state, &link_code(&state, io::stdout().is_terminal()))?;
    let ended = tokio::time::timeout(CODE_LIMIT, async {
        loop {
            let state = cli.until("account.state").await?;
            let step = account(&cli.context).step;
            if !matches!(step, AccountStep::ShowingCode | AccountStep::Joining) {
                return Ok::<_, Error>((state, account(&cli.context)));
            }
        }
    });
    let again = "No device approved this one. Run `kodosi devices link` again.";
    let ended = ended.await;
    let (state, account) = ended.map_err(|_| Error::Other(again.into()))??;
    if account.step != AccountStep::Ready {
        let said = account.message.map(|said| said.to_string());
        return Err(Error::Other(said.unwrap_or_else(|| again.to_owned())));
    }
    cli.show(&state, "This device is approved.")
}

async fn add(cli: &mut Cli) -> Result<()> {
    let words = |event: &Value, _: &Context| {
        format!(
            "On the new phone, open Kodosi and sign in. Choose Scan the code on your computer.\nScan the code below.\n\n{}\nWaiting for the phone. Press Ctrl-C to stop and invalidate the code.",
            picture(event).unwrap_or_default()
        )
    };
    cli.run(json!({"type":"devices.link.offer"}), words).await?;
    let event = tokio::select! {
        event = cli.until("devices.link.offerResolved") => event?,
        stopped = tokio::signal::ctrl_c() => {
            stopped?;
            cli.request(json!({"type":"devices.link.offer.cancel"})).await?;
            return Err(Error::Other("The code no longer works.".into()));
        }
    };
    if cli.json {
        return print_json(&event);
    }
    match (event["outcome"].as_str(), event["message"].as_str()) {
        (Some("approved"), _) => print_text(&format!(
            "{} is approved.",
            event["deviceLabel"].as_str().unwrap_or("The device")
        )),
        (Some("expired"), _) => Err(Error::Other(
            "The code expired. Run `kodosi devices add` again.".into(),
        )),
        (_, reason) => Err(Error::Other(
            reason.unwrap_or("The code no longer works.").to_owned(),
        )),
    }
}

async fn wake(cli: &mut Cli, computer: &str, check: bool) -> Result<()> {
    let id = id(cli, computer, "computer").await?;
    let (kind, limit, words) = if check {
        (
            "power.test",
            CHECK_WAKE_LIMIT,
            "Kodosi can wake the computer.",
        )
    } else {
        ("power.wake", WAKE_LIMIT, "The computer is awake.")
    };
    cli.request(json!({"type":kind,"deviceId":id})).await?;
    let ended = tokio::time::timeout(limit, async {
        loop {
            let state = cli.until("power.state").await?;
            let own = computer_in(&state, &id).cloned().unwrap_or_default();
            if own.get("busy").is_none() {
                return Ok::<_, Error>(own);
            }
        }
    });
    let ended = ended.await;
    let state =
        ended.map_err(|_| Error::Other("The computer did not come back in time.".into()))??;
    let asleep = (!online(&cli.context, &id)).then_some("The computer did not wake.");
    match state["problem"].as_str().or(asleep) {
        Some(problem) => Err(Error::Other(problem.to_owned())),
        None => cli.show(&state, words),
    }
}

fn recovery_key() -> Result<String> {
    if io::stdin().is_terminal() {
        let mut prompt = io::stderr().lock();
        write!(prompt, "Recovery key: ")?;
        prompt.flush()?;
    }
    let mut key = String::new();
    io::stdin().read_line(&mut key)?;
    Ok(key.trim().to_owned())
}

fn stays_awake(power: &Value) -> &'static str {
    match power["keepAwake"].as_str() {
        Some("always") => {
            "This computer stays awake while it is plugged in. On its battery, it stays awake while an agent works."
        }
        Some("never") => "This computer can go to sleep while an agent works.",
        _ => "This computer stays awake while an agent works.",
    }
}

fn listed(context: &Context) -> String {
    let list = context.latest("devices.list");
    let account = account(context);
    let mut lines =
        vec![untrusted(&account).unwrap_or_else(|| "This device is approved.".to_owned())];
    lines.extend(own_reset(&account));
    lines.extend(other_reset(&list["reset"]));
    let devices = rows(list, "devices").map(|device| {
        let id = device["deviceId"].as_str().unwrap_or_default();
        let power = power(context, id).unwrap_or_default();
        let state = if account.device_id.as_deref() == Some(id) {
            "this device".to_owned()
        } else if device["recoveryKey"] == true {
            "recovery key".to_owned()
        } else if online(context, id) {
            "online".to_owned()
        } else {
            text(power, "away")
        };
        let wake = if power["problem"].is_string() {
            "problem"
        } else {
            "note"
        };
        [
            text(device, "label"),
            state,
            short(device, "deviceId"),
            text(power, "keepAwake"),
            text(power, wake),
        ]
    });
    lines.extend(titled(["DEVICE", "", "ID", "STAY AWAKE", "WAKE"], devices));
    lines.join("\n")
}

/// This device asked to start fresh, for which every other device would lose its access.
fn own_reset(account: &AccountState) -> Option<String> {
    let when = after(account.reset.as_ref()?.ready_at_ms);
    Some(format!(
        "This device can start fresh {when}: run `kodosi devices reset` then. An approved device can stop it. With one of your devices, approve this device instead: run `kodosi devices link`."
    ))
}

fn other_reset(reset: &Value) -> Option<String> {
    reset.is_object().then(|| {
        let when = after(reset["readyAtMs"].as_i64().unwrap_or_default());
        format!(
            "\"{}\" asked to start fresh. It can start fresh {when}. This revokes access on all your devices.\nRun `kodosi devices reset-stop` to stop it.",
            text(reset, "deviceLabel")
        )
    })
}

fn after(ready_at: i64) -> String {
    let now = crate::clock::now_signed_ms();
    let left = ready_at.saturating_sub(now);
    match left.saturating_add(59_999) / 60_000 {
        ..=0 => "now".to_owned(),
        minutes @ 1..60 => format!("in {minutes} min"),
        minutes => format!("in {} h", (minutes + 59) / 60),
    }
}

fn link_code(event: &Value, shows_pictures: bool) -> String {
    let waiting = "Waiting for approval. Press Ctrl-C to stop waiting.";
    let Some(code) = event["code"].as_str() else {
        return waiting.to_owned();
    };
    let typed = format!(
        "this code on a device that you already approved\n(choose Approve in the app there, or run `kodosi devices approve <code>`):\n\n    {code}\n\n{waiting}"
    );
    match picture(event).filter(|_| shows_pictures) {
        Some(picture) => format!(
            "Scan this code with Kodosi on a phone that you already approved\n(Settings, Add a device, Scan the code):\n\n{picture}\nOr type {typed}"
        ),
        None => format!("Type {typed}"),
    }
}

/// The QR code of an answer, two of its rows in one line of the terminal.
fn picture(event: &Value) -> Option<String> {
    const QUIET: usize = 4;
    let rows: Vec<_> = rows(event, "qr")
        .filter_map(|row| Some(row.as_str()?.as_bytes()))
        .collect();
    let dark = |x: usize, y: usize| {
        let row = y.checked_sub(QUIET).and_then(|y| rows.get(y));
        row.zip(x.checked_sub(QUIET))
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
