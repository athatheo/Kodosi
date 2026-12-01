use serde::{Deserialize, Serialize};

#[cfg(feature = "host")]
use super::last_value;
use super::{Agent, Output, Permissions};
use crate::terminal::TerminalFace;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Output>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
}

impl AgentSettings {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn is_valid(&self) -> bool {
        [&self.model, &self.effort, &self.context]
            .into_iter()
            .flatten()
            .all(|value| is_value(value))
    }

    /// Switching models without specifying an effort or a context window resets to the new
    /// model's unknown defaults, so clear the previous ones.
    #[must_use]
    pub fn changed(&self, change: &Self) -> Self {
        let of_model =
            |changed: &Option<String>, current: &Option<String>| match (&change.model, changed) {
                (_, Some(value)) => Some(value.clone()),
                (Some(_), None) => None,
                (None, None) => current.clone(),
            };
        Self {
            model: change.model.clone().or_else(|| self.model.clone()),
            effort: of_model(&change.effort, &self.effort),
            context: of_model(&change.context, &self.context),
            permissions: change.permissions.or(self.permissions),
            output: change.output.or(self.output),
            fast: change.fast.or(self.fast),
        }
    }

    /// The settings with the model and the context window that the agent told it runs, which
    /// hold over what Kodosi knew. A model that the agent changed to takes only the window that
    /// the agent told.
    #[must_use]
    pub fn ran(&self, runs: &Self) -> Self {
        let Some(model) = &runs.model else {
            return self.clone();
        };
        let same_model = self.model.as_ref() == Some(model);
        Self {
            model: Some(model.clone()),
            context: runs
                .context
                .clone()
                .or_else(|| self.context.clone().filter(|_| same_model)),
            ..self.clone()
        }
    }
}

#[cfg(feature = "host")]
pub(crate) const NO_RUNNING_AGENT: &str = "No agent runs in front in this session.";

/// Confirmation prompts Claude Code prints before changing model or effort on a warm cache
/// without signaling that it is waiting for input.
#[cfg(feature = "host")]
const CLAUDE_QUESTIONS: [&str; 2] = ["Switch model?", "Change effort level?"];

#[cfg(feature = "host")]
pub(crate) fn asks(questions: &[&str], screen: &str) -> bool {
    screen.lines().any(|line| questions.contains(&line.trim()))
}

/// What the agent of a session changes while it runs, where `face` is the face that its session
/// opens in while it reports to its chat and `settings` are the choices that it runs with.
pub(crate) fn live_of(
    program: Option<&str>,
    face: Option<TerminalFace>,
    settings: Option<&AgentSettings>,
) -> Option<AgentLive> {
    program
        .and_then(Agent::named)
        .map(|agent| agent.live_in(face, settings.and_then(|settings| settings.permissions)))
        .filter(|live| !live.is_empty())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about what the agent does while it runs"
)]
pub struct AgentLive {
    pub model: bool,
    pub effort: bool,
    pub context: bool,
    pub fast: bool,
    pub permissions: Vec<Permissions>,
    pub keeps: bool,
}

impl AgentLive {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

impl Agent {
    #[cfg(feature = "host")]
    pub(crate) const fn screen_questions(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &CLAUDE_QUESTIONS,
            Self::Codex | Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity => &[],
        }
    }

    /// What the agent changes while it runs, where `face` is the face that its session opens in
    /// while it reports to its chat and `permissions` are those that it started with. Copilot CLI's terminal has no
    /// command for its effort or its context window, which only the link of its chat changes.
    /// Antigravity CLI changes its mode while it runs only through its server, which runs in the
    /// chat; its terminal app changes it only with keys. No mode turns back on the checks that its
    /// server started without.
    pub(crate) fn live_in(
        self,
        face: Option<TerminalFace>,
        permissions: Option<Permissions>,
    ) -> AgentLive {
        let mut live = self.live();
        match self {
            Self::Copilot if face.is_some() => {
                live.effort = true;
                live.context = true;
            }
            Self::Antigravity
                if face == Some(TerminalFace::Chat)
                    && permissions != Some(Permissions::Unrestricted) =>
            {
                live.permissions = vec![Permissions::Ask, Permissions::Auto];
            }
            _ => {}
        }
        live
    }

    pub fn live(self) -> AgentLive {
        match self {
            Self::Claude => AgentLive {
                model: true,
                effort: true,
                fast: true,
                keeps: true,
                ..AgentLive::default()
            },
            Self::Codex => AgentLive {
                model: true,
                effort: true,
                fast: true,
                permissions: vec![Permissions::Ask, Permissions::Auto],
                ..AgentLive::default()
            },
            Self::Copilot => AgentLive {
                model: true,
                permissions: Permissions::ALL.to_vec(),
                ..AgentLive::default()
            },
            Self::Cursor => AgentLive {
                permissions: vec![Permissions::Ask, Permissions::Unrestricted],
                ..AgentLive::default()
            },
            Self::Opencode => AgentLive::default(),
            Self::Antigravity => AgentLive {
                model: true,
                effort: true,
                ..AgentLive::default()
            },
        }
    }

    #[cfg(feature = "host")]
    const fn fast_line(self, fast: bool) -> Option<&'static str> {
        match (self, fast) {
            (Self::Claude, true) => Some("/fast on"),
            (Self::Claude, false) => Some("/fast off"),
            (Self::Codex, true) => Some("/model --speed=fast"),
            (Self::Codex, false) => Some("/model --speed=standard"),
            (Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity, _) => None,
        }
    }

    /// Whether the agent's terminal takes the change as a typed command.
    #[cfg(feature = "host")]
    pub(crate) fn types(self, part: &AgentSettings) -> bool {
        self != Self::Copilot || (part.effort.is_none() && part.context.is_none())
    }

    /// The agent's commands for `change`, where `face` is the face that its session opens in while
    /// it reports to its chat and `running` are the permissions that it started with.
    #[cfg(feature = "host")]
    pub(crate) fn live_lines(
        self,
        change: &AgentSettings,
        face: Option<TerminalFace>,
        running: Option<Permissions>,
    ) -> Result<Vec<(String, AgentSettings)>, String> {
        let label = self.label();
        let can = self.live_in(face, running);
        let could = self.live_in(Some(TerminalFace::Chat), running);
        if change.is_empty() {
            return Err("Choose what to change.".to_owned());
        }
        if !change.is_valid() {
            return Err(format!(
                "{label} has no such model, effort or context window."
            ));
        }
        let unchanged = |what: &str| {
            format!(
                "{label} can't change its {what} while it runs. Choose it when you start {label}."
            )
        };
        let refused = |what: &str, chat_can: bool| {
            if chat_can {
                format!(
                    "{label} changes its {what} only through its chat, which isn't connected now."
                )
            } else {
                unchanged(what)
            }
        };
        if change.model.is_some() && !can.model {
            return Err(unchanged("model"));
        }
        if change.effort.is_some() && !can.effort {
            return Err(refused("effort", could.effort));
        }
        if change.context.is_some() && self.context_flag().is_none() {
            return Err(format!("{label} has no context window to choose."));
        }
        if change.context.is_some() && !can.context {
            return Err(refused("context window", could.context));
        }
        if change.fast.is_some() && !can.fast {
            return Err(format!("{label} has no fast mode."));
        }
        if change
            .permissions
            .is_some_and(|permissions| !can.permissions.contains(&permissions))
        {
            return Err(unchanged("permissions"));
        }
        if change.output.is_some() {
            return Err(unchanged("output"));
        }
        let part = |model: Option<&String>, effort: Option<&String>| AgentSettings {
            model: model.cloned(),
            effort: effort.cloned(),
            ..AgentSettings::default()
        };
        let mut lines = Vec::new();
        match (self, &change.model, &change.effort) {
            (Self::Codex, model, effort) if model.is_some() || effort.is_some() => {
                let line = [
                    Some("/model".to_owned()),
                    model.clone(),
                    effort
                        .as_ref()
                        .map(|effort| format!("--reasoning={effort}")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
                lines.push((line, part(model.as_ref(), effort.as_ref())));
            }
            // Kodosi's own words, which only the link of Copilot CLI's chat reads when they hold
            // an effort or a context window.
            (Self::Copilot, model, effort)
                if model.is_some() || effort.is_some() || change.context.is_some() =>
            {
                let line = [
                    Some("/model".to_owned()),
                    model.clone(),
                    effort.as_ref().map(|effort| format!("--effort={effort}")),
                    change
                        .context
                        .as_ref()
                        .map(|context| format!("--context={context}")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
                lines.push((
                    line,
                    AgentSettings {
                        context: change.context.clone(),
                        ..part(model.as_ref(), effort.as_ref())
                    },
                ));
            }
            (Self::Claude | Self::Antigravity, model, effort) => {
                if let Some(model) = model {
                    lines.push((format!("/model {model}"), part(Some(model), None)));
                }
                if let Some(effort) = effort {
                    lines.push((format!("/effort {effort}"), part(None, Some(effort))));
                }
            }
            _ => {}
        }
        if let Some(fast) = change.fast {
            let line = self.fast_line(fast).ok_or_else(|| unchanged("fast mode"))?;
            lines.push((
                line.to_owned(),
                AgentSettings {
                    fast: Some(fast),
                    ..AgentSettings::default()
                },
            ));
        }
        if let Some(permissions) = change.permissions {
            let line = match (self, permissions) {
                (Self::Codex, Permissions::Ask) => {
                    "/permissions :read-only --approval-policy=on-request --reviewer=user"
                }
                (Self::Codex, Permissions::Auto) => {
                    "/permissions :workspace --approval-policy=on-request --reviewer=auto_review"
                }
                (Self::Copilot, Permissions::Ask) => "/permissions default",
                (Self::Copilot, Permissions::Auto) => "/permissions assisted",
                (Self::Copilot, Permissions::Unrestricted) => "/permissions allow-all",
                (Self::Cursor, Permissions::Ask) => "/run-everything off",
                (Self::Cursor, Permissions::Unrestricted) => "/run-everything on",
                // Kodosi's chat takes these lines for the agent's server; the agent has no such
                // command of its own.
                (Self::Antigravity, Permissions::Ask) => "/mode default",
                (Self::Antigravity, Permissions::Auto) => "/mode auto",
                _ => return Err(unchanged("permissions")),
            };
            lines.push((
                line.to_owned(),
                AgentSettings {
                    permissions: Some(permissions),
                    ..AgentSettings::default()
                },
            ));
        }
        Ok(lines)
    }

    #[cfg(feature = "host")]
    pub(crate) fn started_with(self, arguments: &[String]) -> AgentSettings {
        if arguments.is_empty() {
            return AgentSettings::default();
        }
        let value = |flag: &str| last_value(arguments, flag, "");
        let model = last_value(arguments, self.model_flag(), "")
            .filter(|model| is_value(model))
            .map(str::to_owned);
        let effort = self.effort_flag().and_then(|(flag, start)| {
            last_value(arguments, flag, start)
                .and_then(|value| value.strip_prefix(start))
                .filter(|effort| is_value(effort))
                .map(str::to_owned)
        });
        let context = self.context_flag().and_then(|flag| {
            last_value(arguments, flag, "")
                .filter(|context| is_value(context))
                .map(str::to_owned)
        });
        let fast = match self {
            Self::Claude => match value("--fast-mode") {
                Some("on") => Some(true),
                Some("off") => Some(false),
                _ => None,
            },
            Self::Codex => match last_value(arguments, "-c", "service_tier=")
                .and_then(|value| value.strip_prefix("service_tier="))
                .map(|tier| tier.trim_matches('"'))
            {
                Some("fast" | "priority") => Some(true),
                Some("default" | "standard") => Some(false),
                _ => None,
            },
            Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity => None,
        };
        AgentSettings {
            model,
            effort,
            context,
            permissions: self.started_permissions(arguments),
            output: self.started_output(arguments),
            fast,
        }
    }

    #[cfg(feature = "host")]
    fn started_permissions(self, arguments: &[String]) -> Option<Permissions> {
        let has = |flags: &[&str]| has_any(arguments, flags);
        let value = |flag: &str| last_value(arguments, flag, "");
        match self {
            Self::Claude | Self::Antigravity if has(&["--dangerously-skip-permissions"]) => {
                Some(Permissions::Unrestricted)
            }
            Self::Claude => match value("--permission-mode") {
                Some("manual" | "default") => Some(Permissions::Ask),
                Some("auto") => Some(Permissions::Auto),
                Some("bypassPermissions") => Some(Permissions::Unrestricted),
                _ => None,
            },
            Self::Codex if has(&["--dangerously-bypass-approvals-and-sandbox", "--yolo"]) => {
                Some(Permissions::Unrestricted)
            }
            Self::Codex if has(&["--approve-for-me"]) => Some(Permissions::Auto),
            Self::Codex => match value("-s").or_else(|| value("--sandbox")) {
                Some("read-only") => Some(Permissions::Ask),
                Some("danger-full-access") => Some(Permissions::Unrestricted),
                _ => None,
            },
            Self::Copilot if has(&["--yolo", "--allow-all"]) => Some(Permissions::Unrestricted),
            Self::Cursor if has(&["--force", "-f", "--yolo"]) => Some(Permissions::Unrestricted),
            Self::Antigravity => match value("--mode") {
                Some("auto") => Some(Permissions::Auto),
                // `kodosi acp` uses `--mode=` for Ask, whereas `agy` treats it as unset (default).
                Some("") if runs_acp(arguments) => Some(Permissions::Ask),
                Some(_) => None,
                None => match antigravity_setting(arguments, "agentMode").as_deref() {
                    Some("") => Some(Permissions::Ask),
                    Some("auto") => Some(Permissions::Auto),
                    _ => None,
                },
            },
            Self::Opencode if has(&["--auto"]) => Some(Permissions::Auto),
            Self::Opencode if has(&["--yolo", "--dangerously-skip-permissions"]) => None,
            Self::Copilot | Self::Cursor | Self::Opencode => Some(Permissions::Ask),
        }
    }

    #[cfg(feature = "host")]
    fn started_output(self, arguments: &[String]) -> Option<Output> {
        match self {
            Self::Claude => match last_value(arguments, "--settings", r#"{"viewMode""#) {
                Some(settings) if settings.contains(r#""focus""#) => Some(Output::Quiet),
                Some(settings) if settings.contains(r#""verbose""#) => Some(Output::Detailed),
                _ if has_any(arguments, &["--verbose"]) => Some(Output::Detailed),
                _ => Some(Output::Standard),
            },
            Self::Codex => {
                if last_value(arguments, "-c", "hide_agent_reasoning=true").is_some() {
                    Some(Output::Quiet)
                } else if last_value(arguments, "-c", "model_reasoning_summary=detailed").is_some()
                {
                    Some(Output::Detailed)
                } else {
                    Some(Output::Standard)
                }
            }
            Self::Antigravity => match antigravity_setting(arguments, "verbosity").as_deref() {
                Some("low") => Some(Output::Quiet),
                Some("high") => Some(Output::Detailed),
                _ => Some(Output::Standard),
            },
            Self::Copilot | Self::Cursor | Self::Opencode => None,
        }
    }
}

#[cfg(feature = "host")]
fn runs_acp(arguments: &[String]) -> bool {
    matches!(arguments, [program, action, ..]
        if action == "acp" && std::path::Path::new(program).file_name().is_some_and(|name| name == "kodosi"))
}

/// Antigravity CLI only honors the last `--settings` argument.
#[cfg(feature = "host")]
fn antigravity_setting(arguments: &[String], name: &str) -> Option<String> {
    let settings = last_value(arguments, "--settings", "{")?;
    let settings = serde_json::from_str::<serde_json::Value>(settings).ok()?;
    settings.get(name)?.as_str().map(str::to_owned)
}

#[cfg(feature = "host")]
fn has_any(arguments: &[String], flags: &[&str]) -> bool {
    arguments
        .iter()
        .skip(1)
        .any(|argument| flags.contains(&argument.as_str()))
}

fn is_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-/:@+[]".contains(&byte))
}
