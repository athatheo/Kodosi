//! What a tool of an MCP server is called with and what it says. Both can be anything, so only what a
//! person can read is shown.

use serde_json::Value;

use super::{
    MOST_OUTPUT, MOST_TARGET,
    cut::start_of,
    json::{list, text},
    private::{private_address, private_key, private_text, web_source},
};
use crate::chat::steps::ToolDetail;

const MOST_VALUES: usize = 16;
const MOST_VALUE: usize = 200;

pub(super) fn mcp(server: &str, tool: &str, arguments: &Value) -> ToolDetail {
    // Arguments and results are arbitrary MCP payloads. Extract only readable fields. Do not serialize the payloads.
    let input = [
        "query", "pattern", "path", "filename", "owner", "repo", "name", "title", "url",
    ]
    .into_iter()
    .filter_map(|key| {
        let value = mcp_text(text(arguments, key));
        (!value.is_empty() && (key != "url" || web_source(value).is_some()))
            .then(|| format!("{key}: {}", start_of(value, MOST_TARGET)))
    })
    .collect::<Vec<_>>()
    .join("\n");
    ToolDetail::Mcp {
        server: start_of(mcp_text(server), MOST_TARGET).to_owned(),
        tool: start_of(mcp_text(tool), MOST_TARGET).to_owned(),
        input,
        output: String::new(),
        error: String::new(),
        ms: None,
    }
}

pub(super) fn mcp_text(value: &str) -> &str {
    let text = start_of(value.trim(), MOST_OUTPUT);
    let data = |line: &str| line.trim_start().starts_with(['{', '[']);
    if text.lines().any(data) || private_text(text, |address| web_source(address).is_none()) {
        return "";
    }
    text
}

/// What a tool is called with, for the person who decides about it: a line for each value. The
/// values can be anything. So a long one is cut, one of several lines becomes one line, because it
/// would look like more values, and a secret only shows that it is there.
pub(super) fn called_with(arguments: &Value) -> String {
    let mut lines = Vec::new();
    values(arguments, "", &mut lines);
    let mut shown = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index == MOST_VALUES || shown.len() + line.len() > MOST_OUTPUT - 4 {
            shown.push('…');
            break;
        }
        shown.push_str(line);
        shown.push('\n');
    }
    shown.trim_end().to_owned()
}

fn values(value: &Value, name: &str, lines: &mut Vec<String>) {
    let within = |part: &str| {
        let part = one_line(part);
        if name.is_empty() {
            part
        } else {
            format!("{name}.{part}")
        }
    };
    let plain = |value: &Value| match value {
        Value::Null | Value::Object(_) | Value::Array(_) => None,
        Value::String(text) => Some(one_line(text)),
        number => Some(number.to_string()),
    };
    match value {
        _ if lines.len() > MOST_VALUES => {}
        Value::Object(fields) => {
            for (key, value) in fields {
                if private_key(key) {
                    lines.push(format!("{}: …", within(key)));
                } else {
                    values(value, &within(key), lines);
                }
            }
        }
        Value::Array(entries) if entries.iter().any(|entry| plain(entry).is_none()) => {
            for (index, entry) in entries.iter().enumerate() {
                values(entry, &within(&(index + 1).to_string()), lines);
            }
        }
        value => {
            let entries = value
                .as_array()
                .map_or(std::slice::from_ref(value), Vec::as_slice);
            let shown = entries.iter().filter_map(plain).collect::<Vec<_>>();
            if !shown.is_empty() {
                let shown = one_line(&shown.join(", "));
                lines.push(if name.is_empty() {
                    shown
                } else {
                    format!("{name}: {shown}")
                });
            }
        }
    }
}

fn one_line(text: &str) -> String {
    let private = |address: &str| url::Url::parse(address).is_ok_and(|url| private_address(&url));
    if private_text(text, private) {
        return "…".to_owned();
    }
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = words.replace(crate::text::is_hidden, "");
    match start_of(&line, MOST_VALUE) {
        cut if cut.len() < line.len() => format!("{cut}…"),
        _ => line,
    }
}

pub(super) fn visible_content(block: &Value) -> bool {
    block
        .pointer("/annotations/audience")
        .is_none_or(|audience| {
            audience
                .as_array()
                .is_some_and(|roles| roles.iter().any(|role| role == "user"))
        })
}

/// Whether only the person is to see it, and not the agent.
pub(super) fn for_person(block: &Value) -> bool {
    let sees = |who: &str| list(&block["annotations"], "audience").any(|role| role == who);
    sees("user") && !sees("assistant")
}
