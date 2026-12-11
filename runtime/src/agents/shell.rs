use std::{
    borrow::Cow,
    collections::HashMap,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use super::Agent;

#[cfg(unix)]
const START: &str = "\u{1e}kodosi-agents";
#[cfg(unix)]
const END: &str = "\u{1e}end";
#[cfg(unix)]
const PROBE_TIME: Duration = Duration::from_secs(10);
const REUSE_TIME: Duration = Duration::from_secs(600);
#[cfg(unix)]
const MAX_OUTPUT: usize = 512 * 1024;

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
        kodosi_os::process::find_executables_in(program, &path).find(|found| !is_stand_in(found))
    }

    pub(super) fn defines(&self, name: &str) -> bool {
        self.definitions
            .iter()
            .any(|definition| definition.name == name)
    }

    pub(super) fn variable(&self, name: &str) -> Option<&str> {
        self.variables
            .iter()
            .find(|(variable, _)| variable == name)
            .map(|(_, value)| value.as_str())
    }
}

// Visual Studio Code puts a `copilot` on the PATH that only offers to install Copilot CLI.
fn is_stand_in(program: &Path) -> bool {
    program
        .components()
        .any(|part| part.as_os_str() == "copilot-shim")
}

// The installers of the agents put their programs in `~/.local/bin`, which zsh and other shells leave off the PATH.
pub(crate) fn path_with_installed_agents(path: &OsStr, home: &Path) -> Option<OsString> {
    let folder = home.join(".local").join("bin");
    if path.is_empty()
        || !folder.is_dir()
        || std::env::split_paths(path).any(|listed| listed == folder)
    {
        return None;
    }
    std::env::join_paths(std::env::split_paths(path).chain([folder])).ok()
}

#[cfg(unix)]
fn standard_agent_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home {
        dirs.push(home.join(".local").join("bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/opt/homebrew/sbin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(home) = home {
        dirs.push(home.join(".bun").join("bin"));
        dirs.push(home.join(".cargo").join("bin"));
    }
    dirs
}

#[cfg(unix)]
pub(super) fn with_standard_agent_dirs(
    path: Option<OsString>,
    home: Option<&Path>,
) -> Option<OsString> {
    let base = path.or_else(|| std::env::var_os("PATH"));
    let mut entries: Vec<PathBuf> = base
        .as_deref()
        .map(|listed| std::env::split_paths(listed).collect())
        .unwrap_or_default();
    for dir in standard_agent_dirs(home) {
        if dir.is_dir() && !entries.contains(&dir) {
            entries.push(dir);
        }
    }
    if entries.is_empty() {
        return base;
    }
    std::env::join_paths(entries).ok().or(base)
}

fn fallback_facts() -> Facts {
    #[cfg(unix)]
    {
        let home = kodosi_os::fs::home_dir().ok();
        Facts {
            path: with_standard_agent_dirs(None, home.as_deref()),
            ..Facts::default()
        }
    }
    #[cfg(not(unix))]
    {
        Facts::default()
    }
}

static REMEMBERED: Mutex<Option<HashMap<PathBuf, (Instant, Facts)>>> = Mutex::new(None);
static PROBING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn remembered(shell: &Path, usable: impl Fn(Instant) -> bool) -> Option<Facts> {
    REMEMBERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()?
        .get(shell)
        .filter(|(at, _)| usable(*at))
        .map(|(_, facts)| facts.clone())
}

pub(super) async fn facts(shell: &Path, fresh: bool) -> Facts {
    if !fresh && let Some(facts) = remembered(shell, |at| at.elapsed() < REUSE_TIME) {
        return facts;
    }
    let asked = Instant::now();
    let _probing = PROBING.lock().await;
    if let Some(facts) = remembered(shell, |at| at >= asked) {
        return facts;
    }
    if let Some(facts) = probe(shell).await {
        REMEMBERED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(HashMap::new)
            .insert(shell.to_owned(), (Instant::now(), facts.clone()));
        return facts;
    }
    // Keep the last successful probe if a transient timeout hits; never cache a failed empty probe.
    remembered(shell, |_| true).unwrap_or_else(fallback_facts)
}

#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Zsh,
    Bash,
    Fish,
    Posix,
}

#[cfg(unix)]
pub(super) fn family(shell: &Path) -> Option<Family> {
    match shell.file_stem()?.to_str()? {
        "zsh" => Some(Family::Zsh),
        "bash" => Some(Family::Bash),
        "fish" => Some(Family::Fish),
        "sh" | "dash" | "ash" | "ksh" | "mksh" => Some(Family::Posix),
        _ => None,
    }
}

#[cfg(unix)]
fn variables() -> impl Iterator<Item = &'static str> {
    Agent::ALL
        .into_iter()
        .filter_map(|agent| agent.home().map(|(_, variable)| variable))
}

#[cfg(unix)]
pub(super) fn script(family: Family) -> String {
    let names = Agent::ALL.map(Agent::program).join("|");
    let assignments = variables()
        .map(|variable| format!("*{variable}=*"))
        .collect::<Vec<_>>()
        .join("|");
    let report =
        |line: &dyn Fn(&str) -> String| variables().map(line).collect::<Vec<_>>().join("\n");
    match family {
        Family::Zsh => format!(
            r#"print -r -- $'\x1e'kodosi-agents
print -r -- "path"$'\t'"$PATH"
{variables}
for n in ${{(k)aliases}}; do if [[ $n == ({names}) || ${{aliases[$n]}} == ({assignments}) ]]; then print -r -- "alias"$'\t'"$n"$'\t'"${{aliases[$n]//$'\n'/ }}"; fi; done
for n in ${{(k)functions}}; do if [[ $n == ({names}) || ${{functions[$n]}} == ({assignments}) ]]; then print -r -- "function"$'\t'"$n"$'\t'"${{functions[$n]//$'\n'/ }}"; fi; done
print -r -- $'\x1e'end"#,
            variables = report(&|variable| format!(
                r#"v=$(printenv {variable}) && [[ -n $v ]] && print -r -- "variable"$'\t'"{variable}"$'\t'"$v""#
            )),
        ),
        Family::Bash => format!(
            r#"printf '\036kodosi-agents\n'
printf 'path\t%s\n' "$PATH"
{variables}
for n in $(compgen -a); do v=$(alias "$n"); case "$n" in {names}) ;; *) case "$v" in {assignments}) ;; *) continue;; esac;; esac; printf 'alias\t%s\t%s\n' "$n" "${{v//$'\n'/ }}"; done
for n in $(compgen -A function); do v=$(declare -f "$n"); case "$n" in {names}) ;; *) case "$v" in {assignments}) ;; *) continue;; esac;; esac; printf 'function\t%s\t%s\n' "$n" "${{v//$'\n'/ }}"; done
printf '\036end\n'"#,
            variables = report(&|variable| format!(
                r#"v=$(printenv {variable}) && [ -n "$v" ] && printf 'variable\t%s\t%s\n' {variable} "$v""#
            )),
        ),
        Family::Fish => {
            let names = Agent::ALL.map(Agent::program).join(" ");
            let assignments = variables()
                .map(|variable| format!("{variable}="))
                .collect::<Vec<_>>()
                .join("|");
            format!(
                r"printf '\036kodosi-agents\n'
printf 'path\t%s\n' (string join : $PATH)
{variables}
for n in (functions --names)
    set -l body (functions $n | string join ' ')
    if contains -- $n {names}; or string match -q -r -- '{assignments}' $body
        printf 'function\t%s\t%s\n' $n $body
    end
end
printf '\036end\n'",
                variables = report(&|variable| format!(
                    r#"set -l v (printenv {variable}); and test -n "$v"; and printf 'variable\t%s\t%s\n' {variable} "$v""#
                )),
            )
        }
        Family::Posix => format!(
            r#"printf '\036kodosi-agents\npath\t%s\n' "$PATH"
{variables}
printf '\036end\n'"#,
            variables = report(&|variable| format!(
                r#"v=$(printenv {variable}) && [ -n "$v" ] && printf 'variable\t%s\t%s\n' {variable} "$v""#
            )),
        ),
    }
}

#[cfg(unix)]
async fn probe(shell: &Path) -> Option<Facts> {
    let family = family(shell)?;
    let mut facts = if family != Family::Posix {
        match ask(shell, family, true).await {
            Some(facts) => facts,
            None => ask(shell, family, false).await?,
        }
    } else {
        ask(shell, family, false).await?
    };
    let home = kodosi_os::fs::home_dir().ok();
    facts.path = with_standard_agent_dirs(facts.path, home.as_deref());
    Some(facts)
}

#[cfg(unix)]
async fn ask(shell: &Path, family: Family, interactive: bool) -> Option<Facts> {
    use tokio::io::AsyncReadExt as _;

    let mut command = tokio::process::Command::new(shell);
    command.arg("-l");
    if interactive {
        command.arg("-i");
    }
    command
        .arg("-c")
        .arg(script(family))
        .env("TERM", "dumb")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    if let Some(path) = std::env::var_os("PATH")
        .zip(kodosi_os::fs::home_dir().ok())
        .and_then(|(path, home)| path_with_installed_agents(&path, &home))
    {
        command.env("PATH", path);
    }
    kodosi_os::process::without_terminal(command.as_std_mut());
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let mut output = Vec::new();
    let read = async {
        let mut chunk = [0_u8; 8192];
        while output.len() < MAX_OUTPUT && !contains(&output, END.as_bytes()) {
            match stdout.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(count) => output.extend_from_slice(&chunk[..count]),
            }
        }
    };
    if tokio::time::timeout(PROBE_TIME, read).await.is_err() {
        tracing::debug!(shell = %shell.display(), interactive, "the shell did not report its agents in time");
    }
    drop(child.start_kill());
    drop(tokio::time::timeout(Duration::from_secs(1), child.wait()).await);
    parse(&String::from_utf8_lossy(&output))
}

#[cfg(windows)]
async fn probe(_shell: &Path) -> Option<Facts> {
    let session = kodosi_os::process::session_environment();
    let path = session
        .as_ref()
        .and_then(|vars| {
            vars.iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
                .map(|(_, value)| value.clone())
        })
        .map(|registry_path| {
            let mut entries: Vec<PathBuf> = std::env::split_paths(&registry_path).collect();
            if let Some(current) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&current) {
                    if !entries
                        .iter()
                        .any(|existing| existing.as_os_str().eq_ignore_ascii_case(dir.as_os_str()))
                    {
                        entries.push(dir);
                    }
                }
            }
            std::env::join_paths(entries).unwrap_or(registry_path)
        });
    let variables = Agent::ALL
        .into_iter()
        .filter_map(|agent| agent.home().map(|(_, variable)| variable))
        .filter_map(|variable| {
            let value = session
                .as_ref()
                .and_then(|vars| {
                    vars.iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case(variable))
                        .and_then(|(_, value)| value.to_str().map(str::to_owned))
                })
                .or_else(|| std::env::var(variable).ok())?;
            Some((variable.to_owned(), value))
        })
        .filter(|(_, value)| !value.is_empty())
        .collect();
    Some(Facts {
        path,
        variables,
        ..Facts::default()
    })
}

#[cfg(unix)]
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(unix)]
pub(super) fn parse(output: &str) -> Option<Facts> {
    let body = &output[output.find(START)? + START.len()..];
    let body = &body[..body.find(END)?];
    let mut facts = Facts::default();
    for line in body.lines() {
        let mut fields = line.splitn(3, '\t');
        match (fields.next(), fields.next(), fields.next()) {
            (Some("path"), Some(path), None) if !path.is_empty() => {
                facts.path = Some(path.into());
            }
            (Some("variable"), Some(name), Some(value))
                if variables().any(|variable| variable == name)
                    && !value.is_empty()
                    && value.len() <= 4096
                    && !value.chars().any(char::is_control) =>
            {
                facts.variables.push((name.to_owned(), value.to_owned()));
            }
            (Some(kind @ ("alias" | "function")), Some(name), Some(text))
                if !name.is_empty()
                    && name.len() <= 64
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

#[cfg(unix)]
fn alias_value(name: &str, text: &str) -> String {
    text.strip_prefix("alias ")
        .and_then(|text| text.strip_prefix(name))
        .and_then(|text| text.strip_prefix('='))
        .map_or_else(
            || text.to_owned(),
            |value| {
                value
                    .strip_circumfix('\'', '\'')
                    .map_or_else(|| value.to_owned(), |value| value.replace(r"'\''", "'"))
            },
        )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn with_standard_agent_dirs_appends_local_bin_without_reordering() {
        let dir = tempfile::tempdir().unwrap();
        let home = kodosi_os::fs::canonicalize(dir.path()).unwrap();
        let custom = home.join("custom");
        let local_bin = home.join(".local").join("bin");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::create_dir_all(&local_bin).unwrap();

        let augmented = with_standard_agent_dirs(Some(custom.clone().into()), Some(&home)).unwrap();
        let listed: Vec<PathBuf> = std::env::split_paths(&augmented).collect();
        assert_eq!(listed.first(), Some(&custom));
        assert!(listed.contains(&local_bin));
        assert_eq!(
            listed.iter().filter(|entry| *entry == &local_bin).count(),
            1
        );
    }

    #[tokio::test]
    async fn failed_probe_keeps_previous_cached_facts() {
        let dir = tempfile::tempdir().unwrap();
        let root = kodosi_os::fs::canonicalize(dir.path()).unwrap();
        let programs = root.join("programs");
        std::fs::create_dir_all(&programs).unwrap();
        let flag = root.join("fail");
        let shell = root.join("sh");
        kodosi_os::process::write_program(
            &shell,
            &format!(
                "#!/bin/sh\nif [ -e '{}' ]; then exit 1; fi\nprintf '\\036kodosi-agents\\npath\\t%s\\n\\036end\\n' '{}'\n",
                flag.display(),
                programs.display(),
            ),
        )
        .unwrap();

        let first = facts(&shell, true).await;
        assert!(
            first
                .path
                .as_deref()
                .is_some_and(|p| std::env::split_paths(p).any(|entry| entry == programs))
        );

        std::fs::write(&flag, b"").unwrap();
        let after_failure = facts(&shell, true).await;
        assert_eq!(after_failure, first);
    }
}
