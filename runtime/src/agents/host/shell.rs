//! What the person's shell knows of the agents: where it finds programs, which accounts its
//! variables, aliases and functions name.

use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Stdio,
    sync::LazyLock,
    time::{Duration, Instant},
};

use tokio::{io::AsyncReadExt as _, process::Command, time::timeout};

use super::kept::KeptBy;
use crate::{agents::Agent, text::without_escapes};

const REUSE_TIME: Duration = Duration::from_mins(10);
const RETRY_WAIT: Duration = Duration::from_secs(5);
pub(super) const RUN_TIME: Duration = Duration::from_secs(10);
const MOST_OUTPUT: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Facts {
    pub path: Option<OsString>,
    pub variables: Vec<(String, String)>,
    pub definitions: Vec<Definition>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Definition {
    pub name: String,
    pub text: String,
}

impl Facts {
    pub(super) fn executable(&self, program: &str) -> Option<PathBuf> {
        let path = self
            .path
            .as_deref()
            .map(Cow::Borrowed)
            .or_else(|| std::env::var_os("PATH").map(Cow::Owned))?;
        let is_stand_in = |found: &PathBuf| found.iter().any(|part| part == "copilot-shim");
        kodosi_os::process::find_executables_in(program, &path).find(|found| !is_stand_in(found))
    }

    /// Whether the shell starts something with this name, a program or a definition.
    pub(super) fn has(&self, program: &str) -> bool {
        self.definitions.iter().any(|own| own.name == program) || self.executable(program).is_some()
    }

    pub(super) fn variable(&self, name: &str) -> Option<&str> {
        let variable = self.variables.iter().find(|(variable, _)| variable == name);
        variable.map(|(_, value)| value.as_str())
    }

    /// What a program prints when it ends well and in time.
    pub(super) async fn run(&self, program: &Path, arguments: &[&str]) -> Option<String> {
        let mut command = quiet_command(program, self.path.as_deref());
        command
            .args(arguments)
            .env("COPILOT_AUTO_UPDATE", "false")
            .env("DISABLE_AUTOUPDATER", "1");
        let mut helper = kodosi_os::process::spawn_helper(&mut command).ok()?;
        let run = async {
            let mut output = Vec::new();
            let stdout = helper.child.stdout.as_mut()?;
            let mut stdout = stdout.take(MOST_OUTPUT as u64 + 1);
            stdout.read_to_end(&mut output).await.ok()?;
            let whole = output.len() <= MOST_OUTPUT;
            (whole && helper.wait().await.ok()?.success()).then_some(output)
        };
        let output = timeout(RUN_TIME, run).await.ok()??;
        Some(without_escapes(&String::from_utf8_lossy(&output)))
    }
}

/// A program that Kodosi runs for itself, with the path of the person's shell.
pub(super) fn quiet_command(program: &Path, path: Option<&OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    command
}

pub(crate) async fn executable(shell: &Path, program: &str) -> Option<PathBuf> {
    facts(shell, false).await.executable(program)
}

/// A desktop app may start with a minimal PATH. Reuse shell discovery but
/// never propagate account variables or shell definitions to repository tools.
/// Relative entries would resolve inside whichever checkout happens to be open.
pub(crate) async fn tool_path(fresh: bool) -> Option<OsString> {
    let shell = std::env::var_os("KODOSI__RUNTIME__INITIAL_SHELL")
        .filter(|name| !name.is_empty())
        .map_or_else(kodosi_os::process::default_shell, PathBuf::from);
    let path = facts(&shell, fresh)
        .await
        .path
        .or_else(|| std::env::var_os("PATH"))?;
    std::env::join_paths(std::env::split_paths(&path).filter(|folder| folder.is_absolute())).ok()
}

pub(crate) fn path_with_installed_agents(path: &OsStr, home: &Path) -> Option<OsString> {
    let folder = home.join(".local").join("bin");
    let listed = std::env::split_paths(path).any(|listed| listed == folder);
    if path.is_empty() || listed || !folder.is_dir() {
        return None;
    }
    std::env::join_paths(std::env::split_paths(path).chain([folder])).ok()
}

/// What the shell says, at most ten minutes old. When it says nothing, what it said before stays.
pub(super) async fn facts(shell: &Path, fresh: bool) -> Facts {
    static SAID: LazyLock<KeptBy<PathBuf, (Option<Facts>, bool)>> = LazyLock::new(KeptBy::default);

    let asked = Instant::now();
    let kept = SAID.of(shell.to_owned());
    let reading = async {
        match probe(shell).await {
            Some(facts) => (Some(facts), true),
            None => (kept.last().and_then(|(_, (before, _))| before), false),
        }
    };
    let good = |at: Instant, (_, answered): &(Option<Facts>, bool)| {
        let life = if *answered { REUSE_TIME } else { RETRY_WAIT };
        at >= asked || !fresh && at.elapsed() < life
    };
    let (said, _) = kept.get(good, reading).await;
    said.unwrap_or_else(|| Facts {
        path: with_usual_folders(None),
        ..Facts::default()
    })
}

/// The variables that name the account of an agent.
fn account_variables() -> impl Iterator<Item = &'static str> {
    let homes = Agent::ALL.into_iter().map(|agent| agent.known().home);
    homes.flatten().map(|(_, variable)| variable)
}

#[cfg(unix)]
use unix::{probe, with_usual_folders};

#[cfg(unix)]
mod unix {
    use super::*;

    const START: &str = "\u{1e}kodosi-agents";
    const END: &str = "\u{1e}end";
    const PROBE_TIME: Duration = Duration::from_secs(10);
    const MOST_SAID: usize = 512 * 1024;

    /// The path and the folders in which agents usually are, whatever the shell says.
    pub(super) fn with_usual_folders(path: Option<OsString>) -> Option<OsString> {
        let path = path.or_else(|| std::env::var_os("PATH"));
        let mut folders = path
            .as_deref()
            .map_or_default(|path| std::env::split_paths(path).collect::<Vec<_>>());
        let home = kodosi_os::fs::home_dir().unwrap_or_default();
        for usual in [
            home.join(".local/bin"),
            "/opt/homebrew/bin".into(),
            "/opt/homebrew/sbin".into(),
            "/usr/local/bin".into(),
            home.join(".bun/bin"),
            home.join(".cargo/bin"),
        ] {
            if usual.is_absolute() && usual.is_dir() && !folders.contains(&usual) {
                folders.push(usual);
            }
        }
        std::env::join_paths(folders).ok().or(path)
    }

    pub(super) async fn probe(shell: &Path) -> Option<Facts> {
        let script = script(shell.file_stem()?.to_str()?)?;
        // A shell without functions to list needs no start as if a person typed in it.
        let mut said = None;
        if script.contains("function") {
            said = ask(shell, &script, true).await;
        }
        if said.is_none() {
            said = ask(shell, &script, false).await;
        }
        let mut facts = said?;
        facts.path = with_usual_folders(facts.path);
        Some(facts)
    }

    /// What the shell runs to print its path, its account variables, and the aliases and functions
    /// that have the name of an agent or set one of those variables.
    fn script(shell: &str) -> Option<String> {
        let names = Agent::ALL.map(Agent::program).join("|");
        let sets = account_variables().map(|variable| format!("*{variable}=*"));
        let sets = sets.collect::<Vec<_>>().join("|");
        let for_each = |line: &str| {
            let lines = account_variables().map(|variable| line.replace("VARIABLE", variable));
            lines.collect::<Vec<_>>().join("\n")
        };
        let plain = for_each(
            r#"v=$(printenv VARIABLE) && [ -n "$v" ] && printf 'variable\t%s\t%s\n' VARIABLE "$v""#,
        );
        Some(match shell {
            "zsh" => format!(
                r#"print -r -- $'\x1e'kodosi-agents
print -r -- "path"$'\t'"$PATH"
{variables}
for n in ${{(k)aliases}}; do if [[ $n == ({names}) || ${{aliases[$n]}} == ({sets}) ]]; then print -r -- "alias"$'\t'"$n"$'\t'"${{aliases[$n]//$'\n'/ }}"; fi; done
for n in ${{(k)functions}}; do if [[ $n == ({names}) || ${{functions[$n]}} == ({sets}) ]]; then print -r -- "function"$'\t'"$n"$'\t'"${{functions[$n]//$'\n'/ }}"; fi; done
print -r -- $'\x1e'end"#,
                variables = for_each(
                    r#"v=$(printenv VARIABLE) && [[ -n $v ]] && print -r -- "variable"$'\t'"VARIABLE"$'\t'"$v""#
                ),
            ),
            "bash" => format!(
                r#"printf '\036kodosi-agents\n'
printf 'path\t%s\n' "$PATH"
{plain}
for n in $(compgen -a); do v=$(alias "$n"); case "$n" in {names}) ;; *) case "$v" in {sets}) ;; *) continue;; esac;; esac; printf 'alias\t%s\t%s\n' "$n" "${{v//$'\n'/ }}"; done
for n in $(compgen -A function); do v=$(declare -f "$n"); case "$n" in {names}) ;; *) case "$v" in {sets}) ;; *) continue;; esac;; esac; printf 'function\t%s\t%s\n' "$n" "${{v//$'\n'/ }}"; done
printf '\036end\n'"#
            ),
            "fish" => format!(
                r"printf '\036kodosi-agents\n'
printf 'path\t%s\n' (string join : $PATH)
{variables}
for n in (functions --names)
    set -l body (functions $n | string join ' ')
    if contains -- $n {names}; or string match -q -r -- '{sets}' $body
        printf 'function\t%s\t%s\n' $n $body
    end
end
printf '\036end\n'",
                variables = for_each(
                    r#"set -l v (printenv VARIABLE); and test -n "$v"; and printf 'variable\t%s\t%s\n' VARIABLE "$v""#
                ),
                names = names.replace('|', " "),
                sets = sets.replace('*', ""),
            ),
            "sh" | "dash" | "ash" | "ksh" | "mksh" => format!(
                r#"printf '\036kodosi-agents\npath\t%s\n' "$PATH"
{plain}
printf '\036end\n'"#
            ),
            _ => return None,
        })
    }

    async fn ask(shell: &Path, script: &str, interactive: bool) -> Option<Facts> {
        let own = std::env::var_os("PATH").zip(kodosi_os::fs::home_dir().ok());
        let path = own.and_then(|(path, home)| path_with_installed_agents(&path, &home));
        let mut command = quiet_command(shell, path.as_deref());
        command.env_remove("NO_COLOR").arg("-l");
        if interactive {
            command.arg("-i");
        }
        command.arg("-c").arg(script);
        let mut helper = kodosi_os::process::spawn_helper(&mut command).ok()?;
        let mut stdout = helper.child.stdout.take()?;
        let mut output = Vec::new();
        let read = async {
            let mut chunk = vec![0; 8192];
            while output.len() < MOST_SAID
                && !output
                    .windows(END.len())
                    .any(|window| window == END.as_bytes())
                && let Ok(count @ 1..) = stdout.read(&mut chunk).await
            {
                output.extend_from_slice(&chunk[..count]);
            }
        };
        if timeout(PROBE_TIME, read).await.is_err() {
            tracing::debug!(shell = %shell.display(), interactive, "the shell did not report its agents in time");
        }
        let facts = parse(&String::from_utf8_lossy(&output))?;
        // A login script may have launched a persistent service. Once the report
        // is complete, stop only this shell. Abandoned probes drop the whole group.
        drop(helper.child.start_kill());
        drop(timeout(Duration::from_secs(1), helper.wait()).await);
        Some(facts)
    }

    fn parse(output: &str) -> Option<Facts> {
        let (_, said) = output.split_once(START)?;
        let (said, _) = said.split_once(END)?;
        let mut facts = Facts::default();
        for line in said.lines() {
            match line.splitn(3, '\t').collect::<Vec<_>>()[..] {
                ["path", path] if !path.is_empty() => facts.path = Some(path.into()),
                ["variable", name, value]
                    if account_variables().any(|variable| variable == name)
                        && !value.is_empty()
                        && value.len() <= 4096
                        && !value.chars().any(char::is_control) =>
                {
                    facts.variables.push((name.to_owned(), value.to_owned()));
                }
                [kind @ ("alias" | "function"), name, text]
                    if (1..=64).contains(&name.len())
                        && name.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                        }) =>
                {
                    let text = if kind == "alias" {
                        alias_value(name, text)
                    } else {
                        text.to_owned()
                    };
                    facts.definitions.push(Definition {
                        name: name.to_owned(),
                        text: text.chars().take(16 * 1024).collect(),
                    });
                }
                _ => {}
            }
        }
        Some(facts)
    }

    /// Bash prints `alias name='value'`, the others only the value.
    fn alias_value(name: &str, text: &str) -> String {
        let value = text
            .strip_prefix("alias ")
            .and_then(|text| text.strip_prefix(name))
            .and_then(|text| text.strip_prefix('='));
        value.map_or_else(
            || text.to_owned(),
            |value| {
                let quoted = value.strip_circumfix('\'', '\'');
                quoted.map_or_else(|| value.to_owned(), |value| value.replace(r"'\''", "'"))
            },
        )
    }
}

#[cfg(windows)]
use windows::{probe, with_usual_folders};

#[cfg(windows)]
mod windows {
    use super::*;

    pub(super) fn with_usual_folders(path: Option<OsString>) -> Option<OsString> {
        path
    }

    /// The variables that a new terminal gets, which are newer than the ones of this program.
    pub(super) async fn probe(_shell: &Path) -> Option<Facts> {
        let session = kodosi_os::process::session_environment().unwrap_or_default();
        let in_session = |wanted: &str| {
            let variable = session
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(wanted));
            variable.map(|(_, value)| value)
        };
        let path = in_session("PATH").map(|path| {
            let mut folders: Vec<PathBuf> = std::env::split_paths(path).collect();
            for own in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
                let same = |folder: &PathBuf| folder.as_os_str().eq_ignore_ascii_case(&own);
                if !folders.iter().any(same) {
                    folders.push(own);
                }
            }
            std::env::join_paths(folders).unwrap_or_else(|_| path.clone())
        });
        let variables = account_variables().filter_map(|variable| {
            let value = in_session(variable)
                .and_then(|value| value.to_str().map(str::to_owned))
                .or_else(|| std::env::var(variable).ok())?;
            (!value.is_empty()).then(|| (variable.to_owned(), value))
        });
        Some(Facts {
            path,
            variables: variables.collect(),
            ..Facts::default()
        })
    }
}
