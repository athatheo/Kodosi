//! What the words after `kodosi browser` mean, and which of them a canvas refuses.

use std::path::Path;

use shared_browser::{Dialog, Window};

use super::{
    browser_agent::{
        QUICK_LIMIT, Run, agent_browser_command, binary, finished, missing, question, sockets,
    },
    cut,
};
use crate::{canvas::BrowserDoingKind, text::Text};

const NOT_HERE_FLAGS: &[&str] = &[
    "--cdp",
    "--cdp-headers",
    "--capabilities",
    "--max-sessions",
    "--session",
    "--session-name",
    "--restore",
    "--restore-save",
    "--restore-check-url",
    "--restore-check-text",
    "--restore-check-fn",
    "--profile",
    "--executable-path",
    "--engine",
    "--config",
    "--auto-connect",
    "--namespace",
    "--provider",
    "-p",
    "--headed",
    "--debug",
    "--idle-timeout",
    "--action-policy",
    "--confirm-actions",
    "--confirm-interactive",
    "--no-auto-dialog",
];

/// The engine draws what is visible and nothing else. A longer picture repeats that part.
const FULL_PICTURE: &str = "screenshot --full";
const NOT_HERE_COMMANDS: &[&str] = &[
    "connect",
    "install",
    "upgrade",
    "stream",
    "dashboard",
    "mcp",
    "plugin",
    "plugins",
    "poppy",
    "doctor",
];
const GLOBAL_VALUE_FLAGS: &[&str] = &[
    "--headers",
    "--timeout",
    "--user-agent",
    "--proxy",
    "--proxy-bypass",
    "--args",
    "--color-scheme",
    "--max-output",
    "--allowed-domains",
    "--download-path",
    "--state",
    "--viewport",
    "--device",
    "--geolocation",
    "--timezone",
    "--locale",
    "--media",
    "--extension",
    "--channel",
    "--storage-state",
    "--auth-vault",
    "--encryption-key",
    "--init-script",
    "--enable",
    "--capture",
    "--input-mode",
    "--screenshot-dir",
    "--screenshot-quality",
    "--screenshot-format",
    "--ca-cert",
    "--model",
];
const ACTION_VALUE_FLAGS: &[&str] = &[
    "--selector",
    "-s",
    "--depth",
    "-d",
    "--output",
    "-o",
    "--wait",
    "--domain",
    "--origin",
    "--name",
    "--button",
    "--modifiers",
];
const BOOL_FLAGS: &[&str] = &[
    "--json",
    "--observe",
    "--smooth-scrolling",
    "--webgpu",
    "--no-webmcp",
    "--ignore-https-errors",
    "--allow-file-access",
    "--hide-scrollbars",
    "--no-auto-connect",
    "--pin-tab",
    "--no-pin-tab",
    "--no-ca-cert",
    "--use-system-ca",
    "--annotate",
    "--content-boundaries",
    "--relaunch",
    "-v",
    "--verbose",
    "-q",
    "--quiet",
    "--offline",
    "--quick",
    "--fix",
];

pub(super) fn refused_error(refused: &str) -> Text {
    if refused == FULL_PICTURE {
        return Text::plain(
            "A picture of this browser shows what is visible. Scroll and take another one, name an element, or save the whole page with `kodosi browser pdf`.".to_owned(),
        );
    }
    Text::plain(format!(
        "Kodosi runs the browser of this session, so {refused} is not available here. Use the other commands."
    ))
}

fn short_flag(group: &str, flag: char) -> bool {
    // -s, -d and -o take an attached value. Other short flags can be grouped.
    group.starts_with(flag)
        || (!group.starts_with(['s', 'd', 'o'])
            && group.bytes().all(|ch| ch.is_ascii_alphabetic())
            && group.contains(flag))
}

fn positional(arguments: &[String]) -> impl Iterator<Item = &str> {
    let mut rest = arguments.iter().map(String::as_str).peekable();
    let mut literal = false;
    let mut command = false;
    std::iter::from_fn(move || {
        loop {
            let word = rest.next()?;
            if literal || !word.starts_with('-') || (command && word.parse::<i32>().is_ok()) {
                command = true;
                return Some(word);
            }
            if word == "--" {
                literal = true;
            } else if GLOBAL_VALUE_FLAGS.contains(&word)
                || (command && ACTION_VALUE_FLAGS.contains(&word))
                || (BOOL_FLAGS.contains(&word) && matches!(rest.peek(), Some(&("true" | "false"))))
            {
                rest.next()?;
            }
        }
    })
}

fn help_in_kodosi() -> String {
    let all = NOT_HERE_FLAGS
        .iter()
        .chain(NOT_HERE_COMMANDS.iter())
        .chain(&[FULL_PICTURE])
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "In Kodosi:\n\
         - Write `kodosi browser` where this help writes `agent-browser`.\n\
         - `kodosi browser skills` and `kodosi skill canvas` print the same browser guide.\n\
         - Kodosi manages the session browser. Unavailable commands and options: {all}, close --all."
    )
}

pub(crate) struct BrowserCommand<'a> {
    pub(super) arguments: &'a [String],
    pub(super) name: &'a str,
    pub(super) operand: Option<&'a str>,
    dialog_text: Option<&'a str>,
    pub(super) doing: Option<(BrowserDoingKind, Option<&'a str>)>,
}

impl<'a> BrowserCommand<'a> {
    pub(crate) fn parse(arguments: &'a [String]) -> Self {
        use BrowserDoingKind::{Click, Open, Other, Read, Scroll, Type, Wait};

        let mut rest = positional(arguments);
        let name = rest.next().unwrap_or_default();
        let operand = rest.next();
        let dialog_text = if name == "dialog" && operand == Some("accept") {
            rest.next()
        } else {
            None
        };
        let doing = match name {
            "open" | "goto" | "navigate" | "back" | "forward" | "reload" => Some((Open, None)),
            "tab" if operand.is_none() => Some((Read, None)),
            "tab" => Some((Open, None)),
            "click" | "dblclick" | "check" | "uncheck" | "hover" | "focus" | "select" | "drag"
            | "upload" | "tap" => Some((Click, operand)),
            "fill" | "type" => Some((Type, operand)),
            "press" | "key" | "keyboard" | "keydown" | "keyup" => Some((Type, None)),
            "scrollintoview" => Some((Scroll, operand)),
            "scroll" | "swipe" => Some((Scroll, None)),
            "find" => {
                let action = rest.nth(if operand == Some("nth") { 2 } else { 1 });
                let kind = match action {
                    Some("fill" | "type" | "press") => Type,
                    None
                    | Some(
                        "click" | "dblclick" | "check" | "uncheck" | "hover" | "focus" | "select"
                        | "clear" | "drag" | "upload" | "tap",
                    ) => Click,
                    _ => Read,
                };
                Some((kind, None))
            }
            "snapshot" | "get" | "is" | "screenshot" | "console" | "errors" | "pdf" => {
                Some((Read, None))
            }
            "wait" => Some((Wait, None)),
            "" | "session" | "close" => None,
            _ => Some((Other, None)),
        };
        Self {
            arguments,
            name,
            operand,
            dialog_text,
            doing,
        }
    }

    // Forward the original argv. The separator ends option handling, including refusal checks.
    fn options(&self) -> impl Iterator<Item = &'a str> {
        self.arguments
            .iter()
            .map(String::as_str)
            .take_while(|word| *word != "--")
            .filter(|word| word.starts_with('-'))
    }

    pub(super) fn json(&self) -> bool {
        self.options().any(|word| word == "--json")
    }

    pub(super) fn refused(&self) -> Option<&'a str> {
        for word in self.options() {
            let name = word.split('=').next().unwrap_or_default();
            if NOT_HERE_FLAGS.contains(&name) {
                return Some(name);
            }
            let group = name
                .strip_prefix('-')
                .filter(|short| !short.starts_with('-'));
            if group.is_some_and(|group| short_flag(group, 'p')) {
                return Some("-p");
            }
            if self.name == "screenshot"
                && (name == "--full" || group.is_some_and(|group| short_flag(group, 'f')))
            {
                return Some(FULL_PICTURE);
            }
            if matches!(self.name, "close" | "quit" | "exit")
                && (name == "--all" || (group.is_some() && word.contains('a')))
            {
                return Some(word);
            }
        }
        NOT_HERE_COMMANDS.contains(&self.name).then_some(self.name)
    }

    pub(super) fn answers_alone(&self) -> bool {
        self.refused().is_none()
            && (self.arguments.is_empty()
                || matches!(self.name, "help" | "skills")
                || self
                    .options()
                    .any(|word| matches!(word, "--help" | "-h" | "--version" | "-V")))
    }

    pub(crate) async fn answer_alone(
        &self,
        data_root: &Path,
    ) -> Result<Option<(String, i32)>, Text> {
        if !self.answers_alone() {
            return Ok(None);
        }
        if self.name == "skills" {
            return Ok(Some((crate::skills::CANVAS.to_owned(), 0)));
        }
        let binary = binary();
        if let Some(problem) = missing(&binary) {
            return Err(problem);
        }
        let mut command = agent_browser_command(&binary, &sockets(data_root));
        if self.name == "help" {
            command
                .args(self.arguments.iter().filter(|word| *word != "help"))
                .arg("--help");
        } else {
            command.args(self.arguments);
        }
        let run = finished(command, QUICK_LIMIT).await?;
        let text = if self
            .options()
            .any(|word| matches!(word, "--version" | "-V"))
        {
            run.output
        } else {
            format!("{}\n\n{}", help_in_kodosi(), run.output.trim_start())
        };
        Ok(Some((text, run.code)))
    }

    /// agent-browser cannot join a page that waits for an answer, so Kodosi answers for an agent whose tool has ended.
    pub(super) async fn answer(&self, window: &Window, dialog: Dialog) -> Run {
        let accept = match self.operand {
            Some("accept") => true,
            Some("dismiss") => false,
            _ => {
                return Run {
                    code: 0,
                    output: format!("The page asks: \"{}\"", question(&dialog)),
                };
            }
        };
        let text = self.dialog_text.map(str::to_owned);
        let answered = window.answer_dialog(dialog.id, accept, text).await;
        Run {
            code: i32::from(!answered),
            output: if answered {
                "✓ Done".to_owned()
            } else {
                "✗ The browser is busy. Try again.".to_owned()
            },
        }
    }

    /// Whether the command needs an answer to the page's question first.
    pub(super) fn needs_page(&self) -> bool {
        !matches!(self.name, "" | "close" | "dialog" | "session" | "tab")
    }

    pub(super) fn acting(&self) -> bool {
        self.doing.is_some_and(|(kind, _)| {
            !matches!(kind, BrowserDoingKind::Read | BrowserDoingKind::Wait)
        })
    }

    pub(crate) fn opened(&self) -> Option<String> {
        if !matches!(self.name, "open" | "goto" | "navigate") {
            return None;
        }
        let address = url::Url::parse(self.operand?).ok()?;
        matches!(address.scheme(), "http" | "https").then(|| address.origin().ascii_serialization())
    }

    /// Only expose the site or a numbered element. Even a selector or a batch can contain secrets.
    pub(crate) fn words(&self) -> String {
        if let Some(site) = self.opened() {
            return cut(&format!("{} {site}", self.name), 80);
        }
        if (self.name == "highlight"
            || matches!(
                self.doing,
                Some((BrowserDoingKind::Click | BrowserDoingKind::Scroll, Some(_)))
            ))
            && let Some(target) = self.operand
            && let Some(number) = target
                .strip_prefix("@e")
                .or_else(|| target.strip_prefix('e'))
            && !number.is_empty()
            && number.len() <= 10
            && number.bytes().all(|n| n.is_ascii_digit())
        {
            return format!("{} {target}", self.name);
        }
        cut(self.name, 80)
    }
}
