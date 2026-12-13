//! Global agent packages whose postinstall replaces a placeholder executable.
use std::path::Path;

use tokio::io::AsyncReadExt as _;

use super::{Agent, Facts, InstallRoute, Text, major_of, models};

const MAX_WORKSPACE_BYTES: u64 = 64 * 1024;

pub(super) fn blocked(tool: &str, agent: Agent) -> Text {
    text!(
        "Check the install script settings for {agent} in {tool}, then try again.",
        agent = agent.label(),
        tool = tool
    )
}

pub(super) async fn option(
    route: InstallRoute,
    program: &Path,
    package: &str,
    facts: &Facts,
    agent: Agent,
) -> Result<Option<String>, Text> {
    let run = |args| models::run(facts, Some(program), args);
    match route {
        InstallRoute::Npm => {
            let settings = run(&[
                "config",
                "get",
                "--global",
                "ignore-scripts",
                "allow-scripts",
                "strict-allow-scripts",
            ])
            .await;
            npm(settings.as_deref().unwrap_or_default(), package, agent)
        }
        InstallRoute::Pnpm => {
            let (version, ignore) = tokio::join!(
                run(&["--version"]),
                run(&["config", "get", "ignore-scripts"])
            );
            if !matches!(
                ignore.as_deref().map(str::trim),
                Some("undefined" | "false")
            ) {
                return Err(blocked("pnpm", agent));
            }
            match major_of(version.as_deref().map(str::trim)) {
                Some(10) => {
                    let root = run(&["root", "-g"]).await;
                    let contents = workspace(root.as_deref().unwrap_or_default())
                        .await
                        .ok_or_else(|| blocked("pnpm", agent))?;
                    check_approvals(&contents, package, agent)?;
                }
                Some(11) => {}
                None => return Err(blocked("pnpm", agent)),
                // pnpm 12 keeps the approval for the existing global package.
                _ => return Ok(None),
            }
            Ok(Some(format!("--allow-build={package}")))
        }
        _ => Ok(None),
    }
}

fn npm(config: &str, package: &str, agent: Agent) -> Result<Option<String>, Text> {
    let value = |key: &str| config.lines().find_map(|line| line.strip_prefix(key));
    if value("ignore-scripts=") != Some("false") {
        return Err(blocked("npm", agent));
    }
    match (value("allow-scripts="), value("strict-allow-scripts=")) {
        // Older npm runs scripts by default and has no allow list.
        (Some("undefined"), Some("undefined")) => Ok(None),
        (Some(""), Some("false")) => Ok(Some(format!("--allow-scripts={package}"))),
        // A command-line allow list overrides the user's policy. Have npm
        // enforce the existing rules before replacing a working CLI instead.
        (Some(_), Some(_)) => Ok(Some("--strict-allow-scripts".to_owned())),
        _ => Err(blocked("npm", agent)),
    }
}

async fn workspace(root: &str) -> Option<Vec<u8>> {
    let root = Path::new(root.trim());
    if !root.is_absolute() || !root.ends_with("node_modules") {
        return None;
    }
    let file = tokio::fs::File::open(root.with_file_name("pnpm-workspace.yaml"))
        .await
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_WORKSPACE_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    (bytes.len() as u64 <= MAX_WORKSPACE_BYTES).then_some(bytes)
}

// pnpm 10 ignores existing approvals during global updates. Repeating a
// single approval is safe for a map, but overwrites the entire legacy list.
fn check_approvals(contents: &[u8], package: &str, agent: Agent) -> Result<(), Text> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Approvals {
        only_built_dependencies: Option<Vec<String>>,
        allow_builds: Option<std::collections::HashMap<String, bool>>,
    }
    let settings: Approvals =
        serde_yaml::from_slice(contents).map_err(|_| blocked("pnpm", agent))?;
    match (settings.only_built_dependencies, settings.allow_builds) {
        (Some(names), None) if names == [package] => Ok(()),
        (None, Some(allowed)) if allowed.get(package) == Some(&true) => Ok(()),
        (Some(names), None) if names.len() > 1 && names.iter().any(|name| name == package) => Err(
            text!("pnpm 10 could remove other script approvals. Update pnpm and try again."),
        ),
        _ => Err(blocked("pnpm", agent)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npm_limits_scripts_to_the_requested_cli_and_keeps_existing_policy() {
        let option = |settings| npm(settings, "@opencode/cli", Agent::Opencode);
        assert!(option("").is_err());
        assert!(option("ignore-scripts=true\nallow-scripts=\nstrict-allow-scripts=false").is_err());
        assert_eq!(
            option("ignore-scripts=false\nallow-scripts=undefined\nstrict-allow-scripts=undefined")
                .unwrap(),
            None
        );
        assert_eq!(
            option("ignore-scripts=false\r\nallow-scripts=\r\nstrict-allow-scripts=false\r\n")
                .unwrap()
                .as_deref(),
            Some("--allow-scripts=@opencode/cli")
        );
        for settings in [
            "ignore-scripts=false\nallow-scripts=\nstrict-allow-scripts=true",
            "ignore-scripts=false\nallow-scripts=other\nstrict-allow-scripts=false",
        ] {
            assert_eq!(
                option(settings).unwrap().as_deref(),
                Some("--strict-allow-scripts")
            );
        }
    }

    #[test]
    fn pnpm_10_must_preserve_every_approval_and_denial() {
        let approved = |content: &str| {
            check_approvals(content.as_bytes(), "opencode-ai", Agent::Opencode).is_ok()
        };
        assert!(approved("onlyBuiltDependencies: [opencode-ai]"));
        assert!(approved(
            "allowBuilds: {opencode-ai: true, a: true, b: false}"
        ));
        for settings in [
            "",
            "onlyBuiltDependencies: [",
            "onlyBuiltDependencies: [other]",
            "onlyBuiltDependencies: [opencode-ai, other]",
            "allowBuilds: {opencode-ai: false}",
            "onlyBuiltDependencies: [opencode-ai]\nallowBuilds: {opencode-ai: false}",
        ] {
            assert!(!approved(settings), "{settings}");
        }
    }
}
