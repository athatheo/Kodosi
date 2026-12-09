use super::{DosiBody, DosiItem, DosiTone, conversation::clip};

const MAX_ITEMS: usize = 60;
const MAX_BYTES: usize = 12 * 1024;
const MAX_LINE: usize = 1200;

pub(super) fn catch_up(items: &[&DosiItem], whole: bool, now: i64) -> Option<String> {
    let mut lines = Vec::new();
    let mut bytes = 0;
    let mut left_out = false;
    for item in items.iter().rev() {
        let Some(line) = line(item, now) else {
            continue;
        };
        if lines.len() == MAX_ITEMS || bytes + line.len() > MAX_BYTES {
            left_out = true;
            break;
        }
        bytes += line.len() + 1;
        lines.push(line);
    }
    if lines.is_empty() {
        return None;
    }
    lines.reverse();
    let heading = if whole {
        "Earlier in this conversation with the person, from your other conversations and their other computers:"
    } else {
        "Since your last turn, on the person's other computers:"
    };
    let mut text = format!("({heading}\n");
    if left_out {
        text.push_str(
            "[Kodosi left out older messages; use `kodosi dosi search` to look further back.]\n",
        );
    }
    text.push_str(&lines.join("\n"));
    text.push(')');
    Some(text)
}

fn line(item: &DosiItem, now: i64) -> Option<String> {
    let body = match &item.body {
        DosiBody::Person { text, attachments } => format!(
            "The person: {}",
            super::DosiAttachment::words(text, attachments)
        ),
        DosiBody::Text { text, .. } => format!("You: {text}"),
        DosiBody::Reasoning { .. } => return None,
        DosiBody::Tool { .. } => format!("You {}", item.body.deed()?),
        DosiBody::Question {
            question,
            options,
            answer,
            ..
        } => match answer {
            Some(answer) if !answer.is_empty() => format!(
                "You asked: {question} ({}). The person answered: {}",
                options.join(" / "),
                answer.join(", ")
            ),
            _ => format!("You asked: {question} ({}).", options.join(" / ")),
        },
        DosiBody::Notice { tone, text } => match tone {
            DosiTone::Stopped => "[The person stopped that turn.]".to_owned(),
            DosiTone::Failed | DosiTone::SignIn => {
                format!(
                    "[That turn failed: {}]",
                    text.as_deref().unwrap_or("no reason")
                )
            }
            DosiTone::Fresh => return None,
        },
    };
    Some(clip(&format!("[{}] {body}", age(now, item.at)), MAX_LINE))
}

fn age(now: i64, at: i64) -> String {
    const MINUTE_MS: u64 = 60_000;
    const HOUR_MS: u64 = 60 * MINUTE_MS;
    const DAY_MS: u64 = 24 * HOUR_MS;
    let elapsed = u64::try_from(now.saturating_sub(at)).unwrap_or_default();
    if elapsed < MINUTE_MS {
        return "just now".to_owned();
    }
    if elapsed < HOUR_MS {
        return format!("{}m ago", elapsed / MINUTE_MS);
    }
    if elapsed < DAY_MS {
        let hours = elapsed / HOUR_MS;
        let minutes = (elapsed % HOUR_MS) / MINUTE_MS;
        return if minutes == 0 {
            format!("{hours}h ago")
        } else {
            format!("{hours}h {minutes}m ago")
        };
    }
    let days = elapsed / DAY_MS;
    let hours = (elapsed % DAY_MS) / HOUR_MS;
    if hours == 0 {
        format!("{days}d ago")
    } else {
        format!("{days}d {hours}h ago")
    }
}
