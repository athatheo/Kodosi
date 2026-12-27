//! The agent-browser process: how it starts, what it says and how that is told to an agent.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use shared_browser::{Dialog, DialogKind, Driver};
use uuid::Uuid;

use crate::{canvas::CanvasAnswer, text::Text};

pub(super) const QUICK_LIMIT: Duration = Duration::from_secs(30);
pub(super) const MOST_OUTPUT: usize = 1024 * 1024;
const MOST_READ: usize = MOST_OUTPUT + 3;
const DAEMON_IDLE_MS: &str = "60000";
const MISSING_WORD: &str = "Missing arguments for:";
const POWERSHELL_WORDS: &str = "PowerShell drops a word that starts with @ or #. Write a reference without the @ sign, for example e2, and a selector such as \"#name\" in quotes.";

pub(super) struct AgentBrowser {
    binary: PathBuf,
    session: String,
    sockets: PathBuf,
    config: PathBuf,
}

impl AgentBrowser {
    pub(super) fn new(data_root: &Path, binary: PathBuf, id: Uuid) -> Self {
        Self {
            binary,
            session: id.simple().to_string(),
            sockets: sockets(data_root),
            config: data_root.join("browser").join("agent-browser.json"),
        }
    }

    pub(super) async fn forget_pages(&self) {
        let sockets = self.sockets.clone();
        let named = format!("{}.", self.session);
        drop(
            tokio::task::spawn_blocking(move || {
                for file in std::fs::read_dir(sockets).into_iter().flatten().flatten() {
                    if file.file_name().to_string_lossy().starts_with(&named) {
                        drop(std::fs::remove_file(file.path()));
                    }
                }
            })
            .await,
        );
    }

    pub(super) async fn run(
        &self,
        folder: &Path,
        arguments: &[String],
        driver: &Driver,
        limit: Duration,
    ) -> Result<Run, Text> {
        if let Some(problem) = missing(&self.binary) {
            return Err(problem);
        }
        self.prepare().await?;
        let mut command = agent_browser_command(&self.binary, &self.sockets);
        // CDP credentials go in the environment, since other processes can read a command line.
        command
            .env(
                "AGENT_BROWSER_CDP_HEADERS",
                serde_json::json!({ "Authorization": driver.authorization() }).to_string(),
            )
            .arg("--cdp")
            .arg(driver.address())
            .arg("--session")
            .arg(&self.session)
            .arg("--config")
            .arg(&self.config)
            .args(arguments)
            .current_dir(if folder.is_dir() {
                folder
            } else {
                &self.sockets
            });
        finished(command, limit).await
    }

    async fn prepare(&self) -> Result<(), Text> {
        let config = self.config.clone();
        let sockets = self.sockets.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            kodosi_os::fs::create_private_dir(&sockets)?;
            if let Some(folder) = config.parent() {
                kodosi_os::fs::create_private_dir(folder)?;
            }
            if !config.is_file() {
                kodosi_os::fs::write_private(&config, b"{}\n")?;
            }
            Ok(())
        })
        .await
        .map_err(|_| Text::plain("The browser folder could not be made."))?
        .map_err(|error| Text::plain(format!("The browser folder could not be made: {error}")))
    }
}

pub(super) fn binary() -> PathBuf {
    let name = if cfg!(windows) {
        "agent-browser.exe"
    } else {
        "agent-browser"
    };
    std::env::current_exe()
        .ok()
        .map(|program| kodosi_os::fs::canonicalize(&program).unwrap_or(program))
        .and_then(|program| program.parent().map(|folder| folder.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

pub(super) fn sockets(data_root: &Path) -> PathBuf {
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&crate::config::namespace(data_root)) {
        return folder.join("browser");
    }
    data_root.join("browser").join("sockets")
}

pub(super) fn missing(agent_browser: &Path) -> Option<Text> {
    (!agent_browser.is_file())
        .then(|| text!("This Kodosi has no agent-browser for the shared browser."))
}

#[derive(Default)]
pub(super) struct History {
    command_at: Option<Instant>,
    introduced: bool,
}

impl History {
    /// The seconds since a person used the browser, if that was after the last command.
    pub(super) fn since_use(&self, used: Option<Instant>) -> Option<u64> {
        used.filter(|used| self.command_at.is_none_or(|command| *used > command))
            .map(|used| used.elapsed().as_secs())
    }

    pub(super) fn begin(&mut self) {
        self.command_at = Some(Instant::now());
    }

    pub(super) fn format_answer(
        &mut self,
        run: Run,
        session: &str,
        used: Option<u64>,
    ) -> CanvasAnswer {
        let Run {
            output: mut text,
            code,
        } = run;
        if cfg!(windows) && text.starts_with(MISSING_WORD) {
            push_line(&mut text, POWERSHELL_WORDS);
        }
        if code == 0 && !std::mem::replace(&mut self.introduced, true) {
            push_line(
                &mut text,
                &format!(
                    "The browser is on the canvas of {session}. The user can take over there."
                ),
            );
        }
        if let Some(seconds) = used {
            push_line(
                &mut text,
                &format!(
                    "A person used the browser {seconds} s ago. Take a new snapshot before you use refs."
                ),
            );
        }
        CanvasAnswer::Text { text, code }
    }
}

pub(super) struct Run {
    pub(super) code: i32,
    pub(super) output: String,
}

pub(super) fn question(dialog: &Dialog) -> &str {
    match dialog.kind {
        DialogKind::Beforeunload => "Leave this page? Changes that someone made are not saved.",
        _ => &dialog.message,
    }
}

/// agent-browser learns of a question only while it is attached to the page, and waits half a minute without it.
pub(super) fn blocked(dialog: &Dialog, command: &str, person: bool) -> CanvasAnswer {
    let words = question(dialog);
    let answer = "`dialog accept` or `dialog dismiss`";
    let text = if person {
        format!(
            "✗ A person is using the page, and it asks them: \"{words}\" Leave the answer to them, then retry `{command}`. Use {answer} only if they ask you to."
        )
    } else {
        format!("✗ The page asks: \"{words}\" Use {answer}, then retry `{command}`.")
    };
    CanvasAnswer::Text { text, code: 1 }
}

async fn read_most(
    pipe: Option<impl tokio::io::AsyncRead + Unpin>,
) -> std::io::Result<(Vec<u8>, bool)> {
    use tokio::io::AsyncReadExt as _;

    let mut kept = Vec::new();
    let Some(mut pipe) = pipe else {
        return Ok((kept, false));
    };
    (&mut pipe)
        .take(MOST_READ as u64)
        .read_to_end(&mut kept)
        .await?;
    let rest = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await?;
    Ok((kept, rest > 0))
}

pub(super) async fn finished(
    mut command: tokio::process::Command,
    limit: Duration,
) -> Result<Run, Text> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Text::plain(format!("agent-browser did not start: {error}")))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (status, (output, output_cut), (errors, errors_cut)) = tokio::time::timeout(limit, async {
        tokio::try_join!(child.wait(), read_most(stdout), read_most(stderr))
    })
    .await
    .map_err(|_| {
        Text::plain(format!(
            "agent-browser did not answer in {} s.",
            limit.as_secs()
        ))
    })?
    .map_err(|error| Text::plain(format!("agent-browser failed: {error}")))?;
    let mut text = String::from_utf8_lossy_owned(output);
    let errors = String::from_utf8_lossy(&errors);
    if !errors.trim().is_empty() {
        push_line(&mut text, errors.trim_end());
    }
    if output_cut || errors_cut || text.len() > MOST_OUTPUT {
        text.truncate(text.floor_char_boundary(MOST_OUTPUT));
        text.push_str("\n…");
    }
    Ok(Run {
        code: status.code().unwrap_or(1),
        output: text.trim_end().to_owned(),
    })
}

pub(super) fn agent_browser_command(binary: &Path, sockets: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(binary);
    for (variable, _) in std::env::vars_os() {
        if variable.to_string_lossy().starts_with("AGENT_BROWSER_") {
            command.env_remove(variable);
        }
    }
    command
        .env("AGENT_BROWSER_SOCKET_DIR", sockets)
        .env("AGENT_BROWSER_IDLE_TIMEOUT_MS", DAEMON_IDLE_MS)
        .env("AGENT_BROWSER_NO_VERSION_CHECK", "1")
        // Without this it accepts every alert and every page that asks to stay, also when a person closes that page.
        .env("AGENT_BROWSER_NO_AUTO_DIALOG", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    kodosi_os::process::without_terminal(command.as_std_mut());
    command
}

fn push_line(text: &mut String, line: &str) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
}

pub(crate) async fn close_left(data_root: &Path) {
    let sockets = sockets(data_root);
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(sockets)).await);
}
