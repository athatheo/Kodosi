//! How the paths of files that a person pastes are typed for the shell.

use std::path::{Path, PathBuf};

use crate::{
    Error, Result,
    files::{name_of, unreadable},
};

pub(super) fn paste_text<'a>(shell: &str, paths: impl IntoIterator<Item = &'a Path>) -> String {
    paths
        .into_iter()
        .map(|path| escaped(shell, &path.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn escaped(shell: &str, path: &str) -> String {
    let plain = path
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "._-:\\/".contains(character));
    match shell {
        _ if plain => return path.to_owned(),
        "pwsh" | "powershell" | "cmd" => return crate::agents::quote_part(shell, path),
        _ if cfg!(windows) => return format!("\"{path}\""),
        _ => {}
    }
    let mut escaped = String::with_capacity(path.len());
    for character in path.chars() {
        if "\\ ()[]{}<>\"'`!#$&;|*?".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

pub(super) async fn all_there(paths: Vec<PathBuf>) -> Result<()> {
    tokio::task::spawn_blocking(move || {
        for path in &paths {
            if path.to_string_lossy().contains(char::is_control) {
                return Err(Error::Text(text!(
                    "Kodosi cannot type the path of {name} because it contains a line break or tab. Rename it and paste it again.",
                    name = name_of(path)
                )));
            }
            if !path.exists() {
                return Err(Error::Text(unreadable(&name_of(path))));
            }
        }
        Ok(())
    })
    .await
    .map_err(|error| Error::Other(format!("The files could not be found: {error}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_path_goes_to_a_shell_as_ghostty_escapes_a_dropped_file() {
        let paths = [
            Path::new("/Users/me/Library/Application Support/kodosi/files/1/report.pdf"),
            Path::new("/tmp/it's $HOME (1).txt"),
            Path::new("/tmp/plain-name_2.md"),
        ];
        assert_eq!(
            paste_text("zsh", paths),
            [
                r"/Users/me/Library/Application\ Support/kodosi/files/1/report.pdf",
                r"/tmp/it\'s\ \$HOME\ \(1\).txt",
                "/tmp/plain-name_2.md",
            ]
            .join(" ")
        );
    }

    #[test]
    fn a_path_reaches_powershell_and_cmd_as_they_take_it_without_running_it() {
        let invoice = Path::new(r"C:\Users\me\invoice$(Start-Process calc) ’24.pdf");
        assert_eq!(
            paste_text("pwsh", [invoice]),
            r"'C:\Users\me\invoice$(Start-Process calc) ’’24.pdf'"
        );
        assert_eq!(
            paste_text("cmd", [Path::new(r"C:\Users\me\a b.txt")]),
            r#""C:\Users\me\a b.txt""#
        );
        let plain = Path::new(r"C:\Users\me\plain-name_2.md");
        assert_eq!(paste_text("powershell", [plain]), plain.to_string_lossy());
    }
}
