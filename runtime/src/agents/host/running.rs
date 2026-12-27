//! An agent that runs: what its command line says, the lines that change it, and the words that
//! start it again as it runs.

use super::{known::ModelLine, shell_word};
use crate::{
    agents::{
        Agent, Permissions, SessionFace,
        live::{AgentSettings, is_value},
    },
    paths,
};

pub(crate) const NO_RUNNING_AGENT: &str = "No agent runs in front in this session.";
/// Where npm puts them, for a script that does not have the name of its agent.
const PACKAGES: [(&str, Agent); 3] = [
    ("@anthropic-ai/claude-code/", Agent::Claude),
    ("@openai/codex/", Agent::Codex),
    ("@github/copilot/", Agent::Copilot),
];

/// The first of these questions that stands on the screen, on a line of its own or in a frame.
pub(crate) fn asks(questions: &[&'static str], screen: &str) -> Option<&'static str> {
    let beside = |sign: char| sign.is_whitespace() || sign == '│';
    let mut lines = screen.lines().map(|line| line.trim_matches(beside));
    lines.find_map(|line| questions.iter().copied().find(|question| *question == line))
}

/// The last value of a flag that starts so.
pub(super) fn last_value<'a>(arguments: &'a [String], flag: &str, start: &str) -> Option<&'a str> {
    let mut found = None;
    let mut rest = arguments.iter().skip(1);
    while let Some(argument) = rest.next() {
        let value = if argument == flag {
            rest.next().map(String::as_str)
        } else {
            argument
                .strip_prefix(flag)
                .and_then(|value| value.strip_prefix('='))
        };
        found = value.filter(|value| value.starts_with(start)).or(found);
    }
    found
}

impl Agent {
    /// The agent that these words started, also through Node or as the server of a chat.
    pub(crate) fn started_by(words: &[String]) -> Option<Self> {
        let first = words.first()?;
        let mut others = words.iter().skip(1);
        let path = match paths::name(first) {
            "kodosi" if others.next().is_some_and(|action| action == "acp") => {
                let own = words.iter().position(|word| word == "--")?;
                return Self::started_by(&words[own + 1..]);
            }
            "node" | "bun" | "deno" => others.find(|word| !word.starts_with('-'))?,
            _ => first,
        };
        let program = paths::name(path);
        let mut agents = Self::ALL.into_iter();
        let named = agents.find(|agent| agent.program() == program);
        named.or_else(|| {
            if program == "agent" && path.contains("cursor") {
                return Some(Self::Cursor);
            }
            let mut packages = PACKAGES.iter();
            let package = packages.find(|(folder, _)| path.contains(folder));
            package.map(|(_, agent)| *agent)
        })
    }

    pub(crate) fn started_with(self, arguments: &[String]) -> AgentSettings {
        if arguments.is_empty() {
            return AgentSettings::default();
        }
        let known = self.known();
        let value = |(flag, start): (&str, &str)| {
            last_value(arguments, flag, start)
                .and_then(|value| value.strip_prefix(start))
                .filter(|value| is_value(value))
                .map(str::to_owned)
        };
        AgentSettings {
            model: value((known.model_flag, "")),
            effort: known.effort_flag.and_then(value),
            context: known.context_flag.and_then(|flag| value((flag, ""))),
            permissions: known.permissions.read(arguments),
            output: known.output.read(arguments),
            fast: known.fast.read(arguments),
        }
    }

    /// The model, the effort and the context window as words of the command line.
    pub(super) fn model_words(self, settings: &AgentSettings) -> Vec<String> {
        let known = self.known();
        [
            Some((known.model_flag, "", &settings.model)),
            known
                .effort_flag
                .map(|(flag, start)| (flag, start, &settings.effort)),
            known.context_flag.map(|flag| (flag, "", &settings.context)),
        ]
        .into_iter()
        .flatten()
        .filter_map(|(flag, start, value)| {
            let value = shell_word(&format!("{start}{}", value.as_deref()?))?;
            Some(format!("{flag} {value}"))
        })
        .collect()
    }

    /// The words that start it again: what changed since its start, and else what they say now.
    pub(super) fn chosen(
        self,
        arguments: &[String],
        changed: &AgentSettings,
        with_permissions: bool,
    ) -> Vec<String> {
        fn words(now: Option<&[&str]>, said: Vec<String>) -> Vec<String> {
            now.map_or(said, |words| {
                words.iter().filter_map(|word| shell_word(word)).collect()
            })
        }

        let known = self.known();
        let started = self.started_with(arguments);
        let mut chosen = self.model_words(&started.changed(changed));
        if with_permissions {
            let mode = &known.permissions;
            let now = changed
                .permissions
                .map(|now| mode.start(now).unwrap_or_default());
            chosen.extend(words(now, mode.said(arguments)));
        }
        let now = changed
            .output
            .map(|now| known.output.start(now).unwrap_or_default());
        chosen.extend(words(now, known.output.said(arguments)));
        let now = changed
            .fast
            .map(|now| known.fast.start(now).unwrap_or_default());
        chosen.extend(words(now, known.fast.said(arguments)));
        chosen
    }

    /// Whether its terminal takes the line for this change. The chat can change more.
    pub(crate) fn types(self, change: &AgentSettings) -> bool {
        change.is_empty() || self.live_lines(change, None, None).is_ok()
    }

    /// The lines that change a running agent, each with what it changes.
    pub(crate) fn live_lines(
        self,
        change: &AgentSettings,
        face: Option<SessionFace>,
        running: Option<Permissions>,
    ) -> Result<Vec<(String, AgentSettings)>, String> {
        self.takes_live(change, face, running)?;
        Ok(self.lines_of(change))
    }

    /// Whether it can change so while it runs, or why not.
    fn takes_live(
        self,
        change: &AgentSettings,
        face: Option<SessionFace>,
        running: Option<Permissions>,
    ) -> Result<(), String> {
        let (label, known) = (self.label(), self.known());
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
        let can = self.live_in(face, running);
        let in_chat = self.live_in(Some(SessionFace::Chat), running);
        for (what, wanted, can, in_chat) in [
            ("model", change.model.is_some(), can.model, can.model),
            (
                "effort",
                change.effort.is_some(),
                can.effort,
                in_chat.effort,
            ),
            (
                "context window",
                change.context.is_some(),
                can.context,
                in_chat.context,
            ),
        ] {
            if !wanted || can {
                continue;
            }
            return Err(
                if what == "context window" && known.context_flag.is_none() {
                    format!("{label} has no context window to choose.")
                } else if in_chat {
                    format!(
                        "{label} can only change {what} through chat. Reconnect the chat and try again."
                    )
                } else {
                    unchanged(what)
                },
            );
        }
        if change.fast.is_some() && !can.fast {
            return Err(format!("{label} has no fast mode."));
        }
        if change
            .permissions
            .is_some_and(|wanted| !can.permissions.contains(&wanted))
        {
            return Err(unchanged("permissions"));
        }
        if change.output.is_some() {
            return Err(unchanged("output"));
        }
        Ok(())
    }

    fn lines_of(self, change: &AgentSettings) -> Vec<(String, AgentSettings)> {
        let known = self.known();
        let only = AgentSettings::default;
        let (model, effort) = (&change.model, &change.effort);
        let mut lines = Vec::new();
        match known.model_line {
            Some(ModelLine::Apart) => {
                lines.extend(model.as_ref().map(|name| {
                    let part = AgentSettings {
                        model: model.clone(),
                        ..only()
                    };
                    (format!("/model {name}"), part)
                }));
                lines.extend(effort.as_ref().map(|level| {
                    let part = AgentSettings {
                        effort: effort.clone(),
                        ..only()
                    };
                    (format!("/effort {level}"), part)
                }));
            }
            Some(ModelLine::Together(for_effort, for_context)) => {
                let part = AgentSettings {
                    model: model.clone(),
                    effort: effort.clone(),
                    context: change.context.clone(),
                    ..only()
                };
                let words = [
                    ("", model),
                    (for_effort, effort),
                    (for_context, &change.context),
                ];
                let words = words
                    .into_iter()
                    .filter_map(|(start, value)| Some(format!(" {start}{}", value.as_ref()?)));
                if !part.is_empty() {
                    lines.push((format!("/model{}", words.collect::<String>()), part));
                }
            }
            None => {}
        }
        if let Some(line) = change.fast.and_then(|fast| known.fast.line(fast)) {
            lines.push((
                line.to_owned(),
                AgentSettings {
                    fast: change.fast,
                    ..only()
                },
            ));
        }
        let permissions = change.permissions;
        if let Some(line) = permissions.and_then(|wanted| known.permissions.line(wanted)) {
            lines.push((
                line.to_owned(),
                AgentSettings {
                    permissions,
                    ..only()
                },
            ));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::Agent;

    #[test]
    fn an_agent_goes_by_its_program_and_not_by_the_words_after_it() {
        for (words, agent) in [
            ("/opt/bin/claude", Some(Agent::Claude)),
            ("claude", Some(Agent::Claude)),
            (
                "node /lib/node_modules/@github/copilot/index.js",
                Some(Agent::Copilot),
            ),
            (
                "node /lib/node_modules/@openai/codex/bin/codex.js",
                Some(Agent::Codex),
            ),
            (
                "node /opt/lib/node_modules/opencode-ai/bin/opencode",
                Some(Agent::Opencode),
            ),
            ("/opt/bin/cursor-agent", Some(Agent::Cursor)),
            ("/home/ana/.cursor/bin/agent", Some(Agent::Cursor)),
            ("/home/ana/.local/bin/agy", Some(Agent::Antigravity)),
            ("kodosi acp --mode= -- agy acp", Some(Agent::Antigravity)),
            ("kodosi acp -- /bin/zsh", None),
            ("/bin/zsh -c claude", None),
            ("/usr/bin/printf claude", None),
            ("/opt/bin/agent", None),
            ("node", None),
        ] {
            let started = words.split(' ').map(str::to_owned).collect::<Vec<_>>();
            assert_eq!(Agent::started_by(&started), agent, "{words}");
        }
    }
}
