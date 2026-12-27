//! Navigation is opt-in per request. Only one viewer uses this worker. Close
//! each buffer after a lookup but keep the server and its workspace index warm.
//! A person can read without language servers: such a jump asks for the names
//! in the checkout only and starts nothing.

use std::{path::PathBuf, time::Duration};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::watch,
    time::{Instant, sleep, timeout_at},
};

mod matches;
mod server;
mod tools;

use super::worker::{Answer, Folder};
use server::Server;

// Mixed-language navigation should not reload Rust after every script.
const MAX_SERVERS: usize = 2;
const IDLE: Duration = Duration::from_secs(120);
const LOOKUP: Duration = Duration::from_secs(90);

#[derive(Default)]
pub(super) struct Languages {
    recent: Vec<Active>,
}

struct Active {
    server: Server,
    workspace: PathBuf,
    package: PathBuf,
    until: Instant,
}

/// Jump addresses use one-based lines and UTF-16 columns.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Place {
    path: String,
    line: u32,
    column: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_column: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Serialize, Default)]
pub(super) struct Resolution {
    locations: Vec<Place>,
    outside: bool,
}

#[derive(Deserialize)]
pub(super) struct Jump<'a> {
    path: &'a str,
    version: &'a str,
    text: Option<&'a str>,
    line: u32,
    column: u32,
    #[serde(default)]
    implementation: bool,
    /// Whether to ask the language's server. Otherwise only names are searched.
    exact: bool,
}

impl Languages {
    /// Reap both idle and failed processes without a periodic check.
    pub(super) async fn while_idle<T>(&mut self, work: impl Future<Output = T>) -> T {
        tokio::pin!(work);
        while !self.recent.is_empty() {
            let ended = async {
                let mut exits: FuturesUnordered<_> = self
                    .recent
                    .iter_mut()
                    .enumerate()
                    .map(|(index, active)| async move {
                        drop(timeout_at(active.until, active.server.exited()).await);
                        index
                    })
                    .collect();
                exits.next().await
            };
            tokio::select! {
                biased;
                Some(index) = ended => { self.recent.remove(index); }
                result = &mut work => return result,
            }
        }
        work.await
    }

    pub(super) async fn request(
        &mut self,
        folder: &Folder,
        jump: Jump<'_>,
        stop: watch::Receiver<()>,
        preview: impl FnOnce(Vec<Place>),
    ) -> Answer<Resolution> {
        let (tool, language) = tools::for_file(jump.path)?;
        let saved = folder.document(jump.path, jump.version)?;
        let text = jump.text.unwrap_or(&saved);
        if jump.line == 0 || jump.column == 0 || text.len() > 2 * 1024 * 1024 || text.contains('\0')
        {
            return Err("invalid".into());
        }
        let line = text
            .split('\n')
            .nth((jump.line - 1) as usize)
            .ok_or("invalid")?;
        if (jump.column - 1) as usize > line.trim_end_matches('\r').encode_utf16().count() {
            return Err("invalid".into());
        }
        if stop.has_changed().unwrap_or(true) {
            return Err("cancelled".into());
        }
        let lookup = Query {
            jump,
            text,
            tool,
            language,
            stop,
        };
        if !lookup.jump.exact {
            return Ok(Resolution {
                locations: matches::find(folder, &lookup, line).await,
                outside: false,
            });
        }
        let package = tools::project(&folder.root, lookup.jump.path, tool);
        self.recent.retain(|entry| entry.until > Instant::now());
        let known = self
            .recent
            .iter()
            .find(|entry| entry.server.tool == tool && entry.package == package)
            .map(|entry| entry.workspace.clone());
        let warm = known.is_some();
        let precise = self.resolve(folder, &lookup, package, known);
        let suggestions = async {
            // Avoid starting Git for ordinary warm lookups.
            if warm {
                sleep(Duration::from_millis(20)).await;
            }
            let places = matches::find(folder, &lookup, line).await;
            if !places.is_empty() && lookup.pending() {
                preview(places);
            }
        };
        tokio::pin!(precise, suggestions);
        // Deliver at most one preview. Only the server can authorize a jump.
        tokio::select! {
            biased;
            answer = &mut precise => {
                // A server that found nothing, or only library code, has
                // still answered. Never substitute a local namesake.
                if answer.is_err() && lookup.pending() {
                    suggestions.await;
                }
                answer
            }
            () = &mut suggestions => precise.await,
        }
    }

    async fn resolve(
        &mut self,
        folder: &Folder,
        query: &Query<'_>,
        package: PathBuf,
        known: Option<PathBuf>,
    ) -> Answer<Resolution> {
        let tool = query.tool;
        let deadline = Instant::now() + LOOKUP;
        let workspace = if let Some(known) = known {
            known
        } else if tool == "rust-analyzer" && package.join("Cargo.toml").is_file() {
            tools::rust_workspace(&folder.root, &package)
                .await
                .unwrap_or_else(|| package.clone())
        } else {
            package.clone()
        };
        if !query.pending() {
            return Err("cancelled".into());
        }
        let mut server = self
            .recent
            .iter()
            .position(|entry| entry.server.tool == tool && entry.workspace == workspace)
            .map(|index| self.recent.remove(index).server);
        loop {
            let reused = server.is_some();
            let mut active = match server.take() {
                Some(active) => active,
                None => Server::start(&folder.root, &workspace, tool)
                    .await
                    .map_err(|code| tools::failure(tool, code))?,
            };
            if self.recent.len() == MAX_SERVERS {
                self.recent.remove(0);
            }
            let result = self.while_idle(active.jump(folder, query, deadline)).await;
            if reused
                && query.pending()
                && matches!(result, Err("serverStart"))
                && Instant::now() < deadline
            {
                // A cached server may have exited between uses. Only retry
                // the same viewer's read, and only once on a fresh process.
                continue;
            }
            if matches!(&result, Ok(_) | Err("busy" | "unsupported" | "cancelled")) {
                self.recent.push(Active {
                    server: active,
                    workspace,
                    package,
                    until: Instant::now() + IDLE,
                });
            }
            return result.map_err(|code| tools::failure(tool, code));
        }
    }
}

struct Query<'a> {
    jump: Jump<'a>,
    text: &'a str,
    tool: &'static str,
    language: &'static str,
    stop: watch::Receiver<()>,
}
impl Query<'_> {
    fn pending(&self) -> bool {
        !self.stop.has_changed().unwrap_or(true)
    }
    async fn cancelled(&self) {
        let _ = self.stop.clone().changed().await;
    }
}
