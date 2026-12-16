use std::hash::BuildHasher as _;

use super::*;

struct WindowEntry {
    window: DesktopWindow,
    source: Source,
    process: Identity,
}

impl DesktopWindow {
    fn matches(&self, name: &str) -> bool {
        self.title.to_lowercase().contains(name) || self.app.to_lowercase().contains(name)
    }
}

fn select<'a>(
    windows: impl Iterator<Item = &'a DesktopWindow>,
    name: &str,
) -> Result<usize, &'static str> {
    let name = name.trim().to_lowercase();
    let mut rank = 0;
    let mut selected = Err("window_not_found");
    for (index, window) in windows.enumerate() {
        let score = if window.key == name {
            4
        } else if name.starts_with('@') {
            continue;
        } else if window.title.to_lowercase() == name {
            3
        } else if window.app.to_lowercase() == name {
            2
        } else if window.matches(&name) {
            1
        } else {
            continue;
        };
        if score > rank {
            selected = Ok(index);
            rank = score;
        } else if score == rank {
            selected = Err("ambiguous_window");
        }
    }
    selected
}

impl Session {
    async fn catalog(&self) -> Result<(Listing, Vec<WindowEntry>), &'static str> {
        let listing = self.host.0.screen.windows().await.ok_or("unsupported")?;
        #[cfg(target_os = "linux")]
        if listing.login.is_none() {
            return Err("window_identity_unavailable");
        }
        let current = listing.current.borrow();
        if let Some(away) = current.away {
            return Err(match away {
                screen::link::Away::Locked => "locked",
                screen::link::Away::Asleep => "asleep",
                screen::link::Away::AnotherAccount => "another_account",
            });
        }
        if !current.access.screen {
            return Err("recording_required");
        }
        if !current.access.input {
            return Err("accessibility_required");
        }
        let name = |s: &str| s.chars().filter(|c| !c.is_control()).take(256).collect();
        let mut windows = Vec::new();
        let mut processes = HashMap::new();
        for source in &current.windows {
            if source.native == 0
                || source.pid == std::process::id()
                || source.width <= 0.
                || source.height <= 0.
            {
                continue;
            }
            let Some(process) = *processes
                .entry(source.pid)
                .or_insert_with(|| Identity::of(source.pid))
            else {
                continue;
            };
            // Stable across catalog refreshes, not across host or application restarts.
            let key = self.host.0.keys.hash_one((process, source.native));
            windows.push(WindowEntry {
                window: DesktopWindow {
                    key: format!("@{key:016x}"),
                    app: name(&source.app),
                    title: name(&source.title),
                },
                source: source.clone(),
                process,
            });
        }
        drop(current);
        Ok((listing, windows))
    }

    fn private(&self, caller: Caller) -> bool {
        !self.closed()
            && !self.shared()
            && caller.live()
            && match (&self.channel.origin, caller) {
                (None, Caller::Local(_) | Caller::Takeover) => true,
                (Some(origin), Caller::Peer) => !origin.ended.is_cancelled() && self.watchable(),
                _ => false,
            }
    }

    fn bind(&self, run: &mut WindowRun, listing: Listing, entry: WindowEntry) -> Binding {
        let mut binding = listing.bind(entry.source.identity());
        if let Some(origin) = &self.channel.origin {
            binding = binding.operated_from(origin.name(&self.host));
        }
        run.state.window = Some(window_caption(&entry.source));
        run.target = Some(Target {
            process: entry.process,
            app: None,
            binding: binding.clone(),
        });
        binding
    }

    fn install(&self, run: WindowRun) -> Result<(), &'static str> {
        let mut held = lock(&self.host.0.run);
        if held.is_some() {
            return Err("busy");
        }
        if !self.private(run.program) {
            return Err("refused");
        }
        *lock(&self.channel.ended) = None;
        run.changed();
        *held = Some(run);
        Ok(())
    }

    pub(super) async fn open_live(&self, pid: u32, window: u32) -> Result<(), &'static str> {
        let (listing, entries) = self.catalog().await?;
        let entry = entries
            .into_iter()
            .find(|entry| entry.process.pid == pid && entry.source.id == window)
            .ok_or("target_gone")?;
        let mut run = WindowRun::new(&self.channel, Caller::Takeover, Uuid::now_v7());
        let binding = self.bind(&mut run, listing, entry);
        let id = run.id.clone();
        let cancel = run.cancellation.clone();
        self.install(run)?;
        let abandoned = DropGuard::new((), |()| self.stop_transition(&id, 1, "target_gone"));
        self.monitor(&id, &binding);
        let _transition = self.host.0.transitions.lock().await;
        self.begin(&binding, 1, cancel, false, Some(Viewer::Local))
            .await?;
        DropGuard::dismiss(abandoned);
        Ok(())
    }

    fn destination(&self, device: Option<&str>) -> Result<Option<DesktopComputer>, &'static str> {
        let Some(device) = device else {
            return Ok(None);
        };
        if self.channel.origin.is_some() {
            return Err("refused");
        }
        if device == "here"
            || self
                .host
                .0
                .network
                .get()
                .and_then(BackendClient::identity)
                .is_some_and(|me| me.device_id == device)
        {
            return Ok(None);
        }
        lock(&self.host.0.computers)
            .iter()
            .find(|c| c.device == device)
            .cloned()
            .map(Some)
            .ok_or("offline")
    }

    pub(super) async fn use_tool(
        &self,
        program: Caller,
        request: &str,
        tool: Tool,
    ) -> Result<Reply, &'static str> {
        if !self.private(program) || !tool.valid() {
            return Err("refused");
        }
        let (active, route) = {
            let held = lock(&self.host.0.run);
            if let Some(run) = held.as_ref() {
                if !self.same(run) || run.program != program {
                    return Err("busy");
                }
                if run.state.phase != Phase::Agent
                    && !matches!(tool, Tool::WaitResume {} | Tool::Status {})
                {
                    return Err("paused");
                }
                if run.inflight && matches!(tool, Tool::Focus { .. }) {
                    return Err("busy");
                }
                (
                    Some((run.id.clone(), run.state.generation)),
                    run.route.clone(),
                )
            } else {
                (None, None)
            }
        };
        let no_window = || match *lock(&self.channel.ended) {
            Some("stopped") => "stopped",
            _ => "no_window",
        };
        let space = route.as_ref().map(|r| r.computer.clone());
        let destination = |device: Option<&str>| {
            self.destination(device.or_else(|| space.as_ref().map(|c| c.device.as_str())))
        };
        match tool {
            Tool::Spaces {} if program != Caller::Peer => Ok(Reply::Spaces {
                computer: space,
                computers: lock(&self.host.0.computers).clone(),
            }),
            Tool::Spaces {} => Err("refused"),
            Tool::Windows { computer, find } => {
                let computer = destination(computer.as_deref())?;
                if let Some(computer) = computer {
                    let link = match route {
                        Some(link) if link.computer.device == computer.device => link,
                        _ => remote::Route::open(self, computer.clone(), Uuid::now_v7()).await?,
                    };
                    let mut result = link
                        .tool(
                            request,
                            Tool::Windows {
                                computer: None,
                                find,
                            },
                        )
                        .await?;
                    if let Reply::Windows {
                        computer: selected, ..
                    } = &mut result
                    {
                        *selected = Some(computer);
                    }
                    return Ok(result);
                }
                let (_, entries) = self.catalog().await?;
                if !self.private(program) {
                    return Err("refused");
                }
                let query = find.unwrap_or_default().trim().to_lowercase();
                let windows = entries
                    .into_iter()
                    .map(|e| e.window)
                    .filter(|w| w.matches(&query))
                    .take(128)
                    .collect();
                Ok(Reply::Windows {
                    computer: None,
                    windows,
                })
            }
            Tool::Focus {
                computer,
                window,
                find,
            } => {
                let computer = destination(computer.as_deref())?;
                let id = self
                    .channel
                    .origin
                    .as_ref()
                    .map_or_else(Uuid::now_v7, |o| o.run);
                let mut run = WindowRun::new(&self.channel, program, id);
                if let Some(computer) = computer {
                    if let Some(current) = &route
                        && current.computer.device == computer.device
                    {
                        let reply = current
                            .tool(
                                request,
                                Tool::Focus {
                                    computer: None,
                                    window: window.clone(),
                                    find: find.clone(),
                                },
                            )
                            .await?;
                        if !matches!(&reply, Reply::Status { state, .. } if state == "switch") {
                            return Ok(reply);
                        }
                    }
                    run.state.computer = Some(computer.clone());
                    run.route = Some(remote::Route::open(self, computer, id).await?);
                } else {
                    let (listing, mut entries) = self.catalog().await?;
                    let index = select(entries.iter().map(|e| &e.window), &window)?;
                    let entry = entries.swap_remove(index);
                    if let Some((old, _)) = &active {
                        let same = lock(&self.host.0.run).as_ref().is_some_and(|r| {
                            r.id == *old
                                && r.target.as_ref().is_some_and(|t| {
                                    t.process == entry.process
                                        && t.binding.target == entry.source.identity()
                                })
                        });
                        if same {
                            return self
                                .execute(
                                    Writer::Agent(program),
                                    request,
                                    old,
                                    Operation::Inspect { find, image: false },
                                )
                                .await;
                        }
                        // A routed run owns one video link. Only its origin replaces it.
                        if program == Caller::Peer {
                            return Ok(Reply::Status {
                                state: "switch".into(),
                                result: None,
                            });
                        }
                    }
                    self.bind(&mut run, listing, entry);
                }
                self.release(request, active, route).await?;
                self.start(run, request, window, find).await
            }
            Tool::Release {} => {
                self.release(request, active, route).await?;
                Ok(Reply::Status {
                    state: "released".into(),
                    result: None,
                })
            }
            _ if let Some(route) = route => route.tool(request, tool).await,
            Tool::Status {} => {
                let state = self.state(&Viewer::Local);
                match state.phase {
                    Phase::Idle | Phase::Agent => Ok(Reply::Status {
                        state: if state.run.is_none() {
                            "idle"
                        } else {
                            "active"
                        }
                        .into(),
                        result: state.result,
                    }),
                    _ => Err("paused"),
                }
            }
            Tool::WaitResume {} => {
                let (id, _) = active.ok_or_else(no_window)?;
                let mut changes = self.subscribe();
                let wait = async {
                    loop {
                        changes.borrow_and_update();
                        let state = self.state(&Viewer::Local);
                        if state.run.as_deref() != Some(&id) || state.phase == Phase::Stopping {
                            return Err("stopped");
                        }
                        if state.phase == Phase::Agent {
                            return Ok(());
                        }
                        changes.changed().await.map_err(|_| "stopped")?;
                    }
                };
                timeout(Duration::from_secs(45), wait)
                    .await
                    .map_err(|_| "paused")??;
                self.execute(
                    Writer::Agent(program),
                    request,
                    &id,
                    Operation::Inspect {
                        find: None,
                        image: false,
                    },
                )
                .await
            }
            Tool::Use { action } => {
                let (id, _) = active.ok_or_else(no_window)?;
                self.execute(Writer::Agent(program), request, &id, action)
                    .await
            }
        }
    }

    async fn release(
        &self,
        request: &str,
        active: Option<(String, u64)>,
        route: Option<remote::Route>,
    ) -> Result<(), &'static str> {
        let Some((id, generation)) = active else {
            return Ok(());
        };
        let stopped = if let Some(route) = route {
            match route.tool(request, Tool::Release {}).await? {
                Reply::Status { state, .. } if state == "released" => {
                    self.stop(Some(&id), "released")
                }
                Reply::Failed { code, .. } if code == "paused" => return Err("paused"),
                _ => return Err("outcome_unknown"),
            }
        } else {
            Some(
                self.stop_at(Some(&id), Some(generation), "released")
                    .ok_or("paused")?,
            )
        };
        if let Some(stopped) = stopped {
            stopped.cancelled().await;
        }
        if *lock(&self.channel.ended) != Some("released") {
            return Err("outcome_unknown");
        }
        Ok(())
    }

    async fn start(
        &self,
        run: WindowRun,
        request: &str,
        window: String,
        find: Option<String>,
    ) -> Result<Reply, &'static str> {
        let id = run.id.clone();
        let program = run.program;
        let cancel = run.cancellation.clone();
        let binding = run.target.as_ref().map(|t| t.binding.clone());
        let route = run.route.clone();
        self.install(run)?;
        let abandoned = DropGuard::new((), |()| self.stop_transition(&id, 1, "target_gone"));
        if let Some(route) = route {
            let result = route
                .tool(
                    request,
                    Tool::Focus {
                        window,
                        find,
                        computer: None,
                    },
                )
                .await?;
            if !matches!(result, Reply::Observed { .. }) {
                return Ok(result);
            }
            DropGuard::dismiss(abandoned);
            return Ok(result);
        }
        let binding = binding.ok_or("target_gone")?;
        self.monitor(&id, &binding);
        let transition = self.host.0.transitions.lock().await;
        self.begin(&binding, 1, cancel, false, None).await?;
        drop(transition);
        let result = self
            .execute(
                Writer::Agent(program),
                request,
                &id,
                Operation::Inspect { find, image: false },
            )
            .await?;
        DropGuard::dismiss(abandoned);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_matches_outrank_partial_names_and_only_current_refs_break_ties() {
        let window = |key: &str, title: &str| DesktopWindow {
            key: key.into(),
            title: title.into(),
            app: "Editor".into(),
        };
        let windows = [
            window("@1", "Draft copy"),
            window("@2", "Draft copy"),
            window("@3", "Draft"),
            window("@4", "@gone"),
        ];
        let find = |name| select(windows.iter(), name);
        assert_eq!(find(" draFT "), Ok(2));
        assert_eq!(find("Editor"), Err("ambiguous_window"));
        assert_eq!(find("Draft copy"), Err("ambiguous_window"));
        assert_eq!(find("cop"), Err("ambiguous_window"));
        assert_eq!(find("@2"), Ok(1));
        assert_eq!(find("@gone"), Err("window_not_found"));
        assert_eq!(find("missing"), Err("window_not_found"));
    }
}
