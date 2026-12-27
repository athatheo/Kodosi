//! What Kodosi puts beside the agents: a note that they run in Kodosi, its manuals, and the
//! plugins with which each agent finds them.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::json;

use super::{Launch, Launcher, Runner, runner, shell::facts};
use crate::{
    agents::{Agent, AgentAccount},
    skills,
};

pub(crate) const CONTEXT_VARIABLE: &str = "KODOSI_AGENT_CONTEXT";
/// The server that Codex works with in a session, so that its chat can follow it.
pub(crate) const CODEX_VARIABLE: &str = "KODOSI_CODEX_SERVER";
const COPILOT_INSTRUCTIONS: &str = "COPILOT_CUSTOM_INSTRUCTIONS_DIRS";
const COPILOT_SKILLS: &str = "COPILOT_SKILLS_DIRS";
/// The features that Copilot CLI turns on for one run. Its word `--experimental` would turn on more
/// than extensions, and would stay in the person's settings.
const COPILOT_FEATURES: &str = "COPILOT_CLI_ENABLED_FEATURE_FLAGS";
const CLAUDE_PLUGINS: &str = "CLAUDE_CODE_PLUGIN_DIRS";
pub(super) const OPENCODE_CONFIG: &str = "OPENCODE_CONFIG_CONTENT";
const PLUGIN: &str = "plugin";
const CURSOR_PLUGIN: &str = "cursor";
const COPILOT_PLUGIN: &str = "copilot";
pub(super) const ANTIGRAVITY_PLUGIN: &str = "antigravity";
const NOTE: &str = "kodosi.md";

#[derive(Debug, Clone, Default)]
pub(crate) struct Notes {
    pub(crate) shell: PathBuf,
    pub(crate) folder: PathBuf,
    pub(crate) installed: Installed,
    pub(crate) codex_servers: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Installed {
    pub(crate) cursor_plugins: bool,
    pub(crate) opencode_version: Option<u64>,
}

pub(crate) fn notes_folder(data_root: &Path) -> PathBuf {
    data_root.join("agents")
}

pub(crate) const PLUGIN_NAME: &str = "kodosi";

/// The files of `links/` with which an agent tells its chat to Kodosi, for the folder where it loads them.
macro_rules! link {
    ($folder:literal, $($file:literal),+ $(,)?) => {
        [$((concat!($folder, $file), include_str!(concat!("../../../links/", $file)))),+]
    };
}

const CLAUDE_LINK: [(&str, &str); 9] = link!(
    "plugin/hooks/",
    "chat.mjs",
    "claude.js",
    "claude/facts.mjs",
    "claude/history.mjs",
    "claude/link.mjs",
    "claude/messages.mjs",
    "claude/questions.mjs",
    "claude/rows.mjs",
    "claude/turns.mjs",
);

const COPILOT_LINK: [(&str, &str); 8] = link!(
    "copilot/extensions/kodosi/",
    "chat.mjs",
    "copilot/commands.mjs",
    "copilot/events.mjs",
    "copilot/facts.mjs",
    "copilot/history.mjs",
    "copilot/link.mjs",
    "copilot/pictures.mjs",
    "copilot/questions.mjs",
);

const CLAUDE_HOOKS: &str = r#"{
  "modules": ["./claude.js"],
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "kodosi skill context"
          }
        ]
      }
    ]
  }
}
"#;

#[cfg(unix)]
const ANTIGRAVITY_HOOKS: &str = r#"{
  "kodosi": {
    "SessionStart": [
      {
        "type": "command",
        "command": "if [ -n \"$KODOSI_SESSION_ID\" ]; then kodosi internal-agy-context; else printf '{}'; fi"
      }
    ]
  }
}
"#;

#[cfg(not(unix))]
const ANTIGRAVITY_HOOKS: &str = r#"{
  "kodosi": {
    "SessionStart": [
      {
        "type": "command",
        "command": "if defined KODOSI_SESSION_ID (kodosi internal-agy-context) else (echo {})"
      }
    ]
  }
}
"#;

pub(crate) fn write_notes(folder: &Path) -> io::Result<()> {
    let note = skills::CONTEXT.trim();
    let note_with = |head: &str| format!("---\n{head}\n---\n\n{note}\n");
    let manifest = format!(
        "{{\n  \"name\": \"{PLUGIN_NAME}\",\n  \"version\": \"{}\",\n  \"description\": \"Work with the people and agents in Kodosi, show files, apps, or a remote desktop on the canvas, use the shared browser, and co-edit documents.\"\n}}\n",
        crate::PRODUCT_VERSION
    );
    let own = [
        (
            ".github/instructions/kodosi.instructions.md",
            &note_with("applyTo: \"**\"") as &str,
        ),
        (NOTE, &format!("{note}\n")),
        ("plugin/.claude-plugin/plugin.json", &manifest),
        ("plugin/hooks/hooks.json", CLAUDE_HOOKS),
        ("cursor/.cursor-plugin/plugin.json", &manifest),
        ("cursor/rules/kodosi.mdc", &note_with("alwaysApply: true")),
        ("copilot/plugin.json", &manifest),
        (
            // Copilot starts an extension by this name.
            "copilot/extensions/kodosi/extension.mjs",
            include_str!("../../../links/copilot.mjs"),
        ),
        ("antigravity/plugin.json", &manifest),
        ("antigravity/hooks.json", ANTIGRAVITY_HOOKS),
    ];
    skills::put(folder, own)?;
    skills::put(folder, CLAUDE_LINK)?;
    skills::put(folder, COPILOT_LINK)?;
    let ide = ide_enabled(folder);
    for manuals in manuals(folder) {
        skills::put(&manuals, skills::FILES)?;
        skills::tell_ide(&manuals, ide)?;
    }
    Ok(())
}

/// On restart the primary plugin determines what all providers see.
pub(crate) fn ide_enabled(notes: &Path) -> bool {
    skills::tells_ide(&notes.join(PLUGIN).join("skills"))
}

fn manuals(folder: &Path) -> impl Iterator<Item = PathBuf> {
    [PLUGIN, CURSOR_PLUGIN, ANTIGRAVITY_PLUGIN]
        .into_iter()
        .map(|plugin| folder.join(plugin).join("skills"))
}

/// The variables with which the agents of a session find the note, the manuals and the chat, after
/// what the person named.
pub(crate) fn variables(notes: &Path) -> Vec<(&'static str, String)> {
    let plugin = plugin(notes, PLUGIN, ".claude-plugin/plugin.json");
    let skills = plugin
        .as_deref()
        .map(|plugin| Path::new(plugin).join("skills"));
    let skills = skills.as_deref().and_then(Path::to_str);
    let separator = if cfg!(windows) { ";" } else { ":" };
    let own = [
        (COPILOT_INSTRUCTIONS, ",", notes.to_str()),
        (COPILOT_SKILLS, ",", skills),
        (COPILOT_FEATURES, ",", Some("EXTENSIONS")),
        (CLAUDE_PLUGINS, separator, plugin.as_deref()),
    ];
    let own = own.into_iter().filter_map(|(variable, separator, own)| {
        let mut named = std::env::var(variable).unwrap_or_default();
        if !named.is_empty() {
            named.push_str(separator);
        }
        named.push_str(own?);
        Some((variable, named))
    });
    own.collect()
}

/// The folder of a plugin that `write_notes` made.
fn plugin(notes: &Path, name: &str, manifest: &str) -> Option<String> {
    let plugin = notes.join(name);
    let made = plugin.join(manifest).is_file();
    plugin.to_str().filter(|_| made).map(str::to_owned)
}

pub(super) fn copilot_words(notes: &Path) -> Vec<String> {
    let plugin = plugin(notes, COPILOT_PLUGIN, "plugin.json");
    plugin.map_or_default(|plugin| vec!["--plugin-dir".to_owned(), plugin])
}

pub(super) fn cursor_plugin(notes: &Path) -> Option<String> {
    plugin(notes, CURSOR_PLUGIN, ".cursor-plugin/plugin.json")
}

pub(super) fn opencode_config(notes: &Path) -> Option<String> {
    let note = notes.join(NOTE);
    let note = note.to_str().filter(|_| note.is_file())?;
    Some(json!({ "instructions": [note] }).to_string())
}

impl Launcher {
    /// Puts the note, the manuals and the plugins beside the agents.
    pub(crate) fn settle_in(&self) {
        if let Err(error) = write_notes(&self.notes) {
            tracing::warn!(%error, "the note for agents was not written");
        }
        if let Err(error) = self.mount_plugin(false) {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not linked");
        }
    }

    /// Agents hear of the IDE only while this computer shows Code.
    pub(crate) fn tell_ide(&self, on: bool) {
        for manuals in manuals(&self.notes) {
            if let Err(error) = skills::tell_ide(&manuals, on) {
                tracing::warn!(%error, on, "the IDE manual for agents was not changed");
            }
        }
    }

    /// Takes back what Kodosi changed in the agents' own folders.
    pub(crate) fn clear_up(&self) {
        if let Err(error) = self.unmount_plugin() {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not removed");
        }
    }

    /// The Codex that this line starts, with the account that its command names.
    async fn codex_of(self: &Arc<Self>, line: &str) -> Option<Runner> {
        let catalog = self.known_catalog(false).await;
        let accounts = catalog.get(Agent::Codex).map(|here| &here.accounts);
        let named = |account: &&AgentAccount| line.starts_with(&account.command);
        match accounts.and_then(|accounts| accounts.iter().find(named)) {
            Some(account) => runner(&self.shell, &self.home, Agent::Codex, account).await,
            None => Runner::usual(&facts(&self.shell, false).await, Agent::Codex),
        }
    }

    /// Puts into the agent's own folders what it needs before the line starts it in this folder.
    pub(crate) async fn prepare(self: &Arc<Self>, launch: &Launch, folder: Option<PathBuf>) {
        if launch.line.contains(CODEX_VARIABLE)
            && let Some(runner) = self.codex_of(&launch.line).await
        {
            self.until_codex_answers(&runner).await;
        }
        let Some((agent, account)) = launch.agent.clone() else {
            return;
        };
        let launcher = Arc::clone(self);
        let preparing = move || launcher.prepare_here(agent, account.as_deref(), folder.as_deref());
        drop(tokio::task::spawn_blocking(preparing).await);
    }

    pub(super) fn prepare_here(&self, agent: Agent, account: Option<&Path>, folder: Option<&Path>) {
        if let Err(error) = (agent.known().prepare)(self, account, folder) {
            let agent = agent.label();
            tracing::warn!(%error, agent, "an agent starts without all that Kodosi has for it");
        }
    }
}
