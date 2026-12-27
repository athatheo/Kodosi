//! A branch of a repository in a folder of its own, for one session.

use crate::{Error, Result};

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
pub(crate) use host::{
    Worktree, create, git_directory, main_repository, remove_unchanged, repository,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeChanges {
    pub added: u32,
    pub removed: u32,
}

pub(crate) fn check_branch_text(name: &str) -> Result<()> {
    let plain = !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/'))
        && !name.starts_with(['-', '/', '.'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//");
    plain.ok_or_else(|| {
        Error::Refused(text!(
            "Use letters, numbers, dots, dashes and slashes in a branch name."
        ))
    })
}
