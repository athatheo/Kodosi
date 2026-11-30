use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{KodosiError, Result};

#[cfg(unix)]
mod prompt_marks;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{KodosiPty, PtyReader, open_files, process_group, process_session, process_start};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{KodosiPty, PtyReader, process_start};

/// A read of at least this much output shows that more of the program's write may follow. macOS
/// hands a write over in pieces of 1 KiB, and a Linux read of 4095 bytes found the line buffer
/// full. A read of the console's pipe on Windows shows nothing of the kind.
const PIECE: Option<usize> = if cfg!(target_os = "macos") {
    Some(1024)
} else if cfg!(windows) {
    None
} else {
    Some(4095)
};

impl PtyReader {
    /// Reads the rest of a write after a read put `filled` bytes of it in `buf`. While a read
    /// returns a whole piece, the program may have written more at once, so the next piece is
    /// awaited for at most `next_piece`, and the whole rest for at most `whole_rest`. A read that
    /// ends the terminal ends this too, and the next read reports it.
    pub async fn read_rest(
        &mut self,
        buf: &mut [u8],
        mut filled: usize,
        next_piece: Duration,
        whole_rest: Duration,
    ) -> usize {
        let rest = async {
            let mut piece = filled;
            while PIECE.is_some_and(|whole| piece >= whole) && filled < buf.len() {
                piece = match tokio::time::timeout(next_piece, self.read(&mut buf[filled..])).await
                {
                    Ok(Ok(count)) => count,
                    Ok(Err(_)) | Err(_) => 0,
                };
                filled += piece;
            }
        };
        let _ = tokio::time::timeout(whole_rest, rest).await;
        filled
    }
}

pub struct ProcessStart {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub variables: Vec<(String, String)>,
    pub directory: PathBuf,
}

/// Windows has no POSIX process groups; foreground inspection tracks the
/// process PID directly.
#[cfg(windows)]
pub const fn process_group(_pid: u32) -> Option<u32> {
    None
}

#[cfg(windows)]
pub const fn open_files(_group: u32) -> Option<Vec<PathBuf>> {
    None
}

pub const CONSOLE_HOST: bool = cfg!(windows);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownStage {
    Interrupt,
    Hangup,
    Terminate,
    Force,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    Reaped,
    TimedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Read(usize),
    Wrote(usize),
}

fn program_identity(arguments: &[String]) -> Option<&'static str> {
    let executable = Path::new(arguments.first()?).file_name()?.to_str()?;
    // `kodosi acp -- <agent>` runs the agent's server for the terminal's chat.
    if executable == "kodosi" && arguments.get(1).is_some_and(|action| action == "acp") {
        let agent = arguments.iter().position(|argument| argument == "--")?;
        return program_identity(&arguments[agent + 1..]);
    }
    let candidate = if matches!(executable, "node" | "bun" | "deno") {
        arguments
            .iter()
            .skip(1)
            .find(|argument| !argument.starts_with('-'))?
            .as_str()
    } else {
        arguments.first()?.as_str()
    };
    let basename = Path::new(candidate).file_name()?.to_str()?;
    match basename {
        "claude" => Some("claude"),
        "copilot" => Some("copilot"),
        "codex" | "codex.js" => Some("codex"),
        "opencode" => Some("opencode"),
        "agy" => Some("antigravity"),
        "cursor-agent" | "agent" if basename == "cursor-agent" || candidate.contains("cursor") => {
            Some("cursor")
        }
        _ if candidate.contains("@anthropic-ai/claude-code/") => Some("claude"),
        _ if candidate.contains("@github/copilot/") => Some("copilot"),
        _ if candidate.contains("@openai/codex/") => Some("codex"),
        _ => None,
    }
}

fn validate_working_dir(working_dir: Option<&str>) -> Result<Option<&Path>> {
    let Some(directory) = working_dir.filter(|value| !value.trim().is_empty()) else {
        return Ok(None);
    };
    let directory = Path::new(directory);
    if directory.is_dir() {
        Ok(Some(directory))
    } else {
        Err(KodosiError::Spawn(format!(
            "working directory does not exist or is not a directory: {}",
            directory.display()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::program_identity;

    #[test]
    fn provider_identity_uses_executable_not_prompt_arguments() {
        for (arguments, expected) in [
            (vec!["/opt/bin/claude"], Some("claude")),
            (vec!["claude"], Some("claude")),
            (
                vec!["node", "/lib/node_modules/@github/copilot/index.js"],
                Some("copilot"),
            ),
            (
                vec!["node", "/lib/node_modules/@openai/codex/bin/codex.js"],
                Some("codex"),
            ),
            (vec!["/opt/bin/cursor-agent"], Some("cursor")),
            (vec!["/home/ana/.local/bin/agy"], Some("antigravity")),
            (
                vec!["node", "/opt/lib/node_modules/opencode-ai/bin/opencode"],
                Some("opencode"),
            ),
            (
                vec!["kodosi", "acp", "--mode=", "--", "agy", "acp"],
                Some("antigravity"),
            ),
            (vec!["kodosi", "acp", "--", "/bin/zsh"], None),
            (vec!["/bin/zsh", "-c", "claude"], None),
            (vec!["/usr/bin/printf", "claude"], None),
            (vec!["node"], None),
        ] {
            assert_eq!(
                program_identity(&arguments.into_iter().map(str::to_owned).collect::<Vec<_>>()),
                expected
            );
        }
    }
}
