use std::{
    collections::{HashMap, HashSet},
    mem::DropGuard,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use serde_json::{Value, json};
use stream::{Codec, FrameKind, Size};
use tokio::{
    io::{AsyncBufReadExt as _, BufReader},
    net::TcpListener,
    process::{Child, Command},
    sync::{mpsc, oneshot, watch},
};

use crate::{
    Error, Privacy,
    devtools::{self, Devtools},
    host::AdblockConfig,
    link::{EncodedFrame, EngineTab, FromEngine, ToEngine},
    socket::{Report, Socket},
    window::Event,
};

const START_LIMIT: Duration = Duration::from_secs(30);
pub(crate) const ATTACH_LIMIT: Duration = Duration::from_secs(5);
const COMMANDS: usize = 256;
const QUIT_LIMIT: Duration = Duration::from_secs(5);
const LINK_FILE: &str = "link.json";
const BUNDLE_PROGRAM: &str = "Contents/MacOS/Kodosi Browser";

#[derive(Default)]
pub(crate) struct Routes {
    windows: HashMap<i64, mpsc::Sender<Event>>,
    tabs: HashMap<i64, i64>,
    targets: HashMap<String, i64>,
    sessions: HashMap<String, String>,
    session_of_target: HashMap<String, String>,
    downloads: HashMap<String, i64>,
    pages: HashMap<String, mpsc::UnboundedSender<devtools::Event>>,
    opening: HashMap<i64, oneshot::Sender<String>>,
    asked: HashMap<i64, watch::Sender<Option<String>>>,
    attaching: HashSet<String>,
    last_tabs: Vec<EngineTab>,
    pending_tabs: HashSet<i64>,
    pending_layers: HashMap<i64, (u32, u32)>,
    behind: HashSet<i64>,
}

impl Routes {
    fn sender_of_tab(&self, tab: i64) -> Option<mpsc::Sender<Event>> {
        self.windows.get(self.tabs.get(&tab)?).cloned()
    }

    fn sender_of_session(&self, session: &str) -> Option<(i64, mpsc::Sender<Event>)> {
        let target = self.sessions.get(session)?;
        let window = *self.targets.get(target)?;
        Some((window, self.windows.get(&window)?.clone()))
    }

    fn place(&mut self) {
        self.tabs.clear();
        self.targets.clear();
        let mut placed: HashMap<i64, Vec<EngineTab>> = HashMap::new();
        for tab in &self.last_tabs {
            if !self.windows.contains_key(&tab.window) {
                continue;
            }
            self.tabs.insert(tab.id, tab.window);
            if let Some(target) = &tab.target {
                self.targets.insert(target.clone(), tab.window);
            }
            if !self.pending_tabs.contains(&tab.window) {
                placed.entry(tab.window).or_default().push(tab.clone());
            }
        }
        for (&window, sender) in &self.windows {
            if self.pending_tabs.contains(&window) {
                continue;
            }
            let tabs = placed.remove(&window).unwrap_or_default();
            let active = tabs
                .iter()
                .find(|tab| tab.selection.is_some())
                .map(|tab| tab.id);
            if let Err(mpsc::error::TrySendError::Full(_)) =
                sender.try_send(Event::Tabs { tabs, active })
            {
                // Coalesce only this window's missed reports. Its receiver
                // reads the latest state when it reaches this queue position.
                self.pending_tabs.insert(window);
                let sender = sender.clone();
                tokio::spawn(async move { drop(sender.send(Event::RefreshTabs).await) });
            }
        }
    }
}

// A viewer and an automation client can open tabs at the same time. Match
// the reply to the request, never to the next tab that happens to appear.
pub(crate) struct Opening {
    engine: Arc<Engine>,
    ask: i64,
    target: watch::Receiver<Option<String>>,
}

impl Opening {
    pub(crate) fn tab(&self, tabs: &[EngineTab]) -> Option<i64> {
        let target = self.target.borrow();
        let name = target.as_deref()?;
        tabs.iter()
            .find(|tab| tab.target.as_deref() == Some(name))
            .map(|tab| tab.id)
    }

    pub(crate) async fn wait(mut self) -> Option<String> {
        tokio::time::timeout(ATTACH_LIMIT, self.target.changed())
            .await
            .ok()?
            .ok()?;
        self.target.borrow().clone()
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        self.engine.routes().asked.remove(&self.ask);
    }
}

pub(crate) struct OpenedPage {
    pub page: i64,
    pub target: String,
    pub session: String,
    pub events: mpsc::UnboundedReceiver<devtools::Event>,
}

pub(crate) struct Engine {
    pub(crate) process: Option<u32>,
    devtools: Devtools,
    address: String,
    encodable: Vec<Codec>,
    commands: mpsc::Sender<ToEngine>,
    routes: Arc<Mutex<Routes>>,
    placed: watch::Sender<()>,
    stopped: watch::Sender<bool>,
    kept: Mutex<Option<oneshot::Sender<()>>>,
    downloads: PathBuf,
    next_window: AtomicI64,
    next_page: AtomicI64,
    next_ask: AtomicI64,
}

impl Engine {
    pub(crate) async fn start(
        program: &Path,
        profiles: &Path,
        profile: &str,
        system_keychain: bool,
        privacy: &Privacy,
        mut adblock: watch::Receiver<AdblockConfig>,
    ) -> Result<Arc<Self>, Error> {
        let folder = profiles.join(profile);
        tokio::fs::create_dir_all(&folder).await?;
        let socket = Socket::open().await?;
        let link = folder.join(LINK_FILE);
        socket.write_address(&link).await?;
        let port = free_port().await?;
        let mut process = launch(
            program,
            &arguments(&folder, &link, port, system_keychain, privacy),
        )?;
        let address = wait_for_address(port, &mut process).await?;
        let (kept, released) = oneshot::channel();
        let process_id = process.id();
        keep(process, released);
        let (devtools, events) = Devtools::connect(&address).await?;
        let downloads = folder.join("downloads");
        tokio::fs::create_dir_all(&downloads).await?;
        devtools
            .call(
                "Browser.setDownloadBehavior",
                json!({
                    "behavior": "allowAndName",
                    "downloadPath": downloads,
                    "eventsEnabled": true,
                }),
                None,
            )
            .await?;
        let (commands, waiting) = mpsc::channel(COMMANDS);
        let (reports_in, mut reports) = mpsc::channel(COMMANDS);
        tokio::spawn(async move {
            if let Err(problem) = socket.accept(waiting, reports_in).await {
                tracing::warn!(%problem, "the browser's link is gone");
            }
        });
        let Some(Report::Said(FromEngine::Encodes { codecs: encodable })) = reports.recv().await
        else {
            return Err(Error::Engine(
                "the browser did not say what it encodes".to_owned(),
            ));
        };
        let engine = Arc::new(Self {
            process: process_id,
            devtools,
            address,
            encodable,
            commands,
            routes: Arc::default(),
            placed: watch::Sender::new(()),
            stopped: watch::Sender::new(false),
            kept: Mutex::new(Some(kept)),
            downloads,
            next_window: AtomicI64::new(1),
            next_page: AtomicI64::new(1),
            next_ask: AtomicI64::new(1),
        });
        let initial = adblock.borrow_and_update().clone();
        engine.command(ToEngine::Adblock {
            enabled: initial.enabled,
            excluded: initial.excluded,
        });
        tokio::spawn(follow(Arc::clone(&engine), events, reports, adblock));
        Ok(engine)
    }

    #[cfg(test)]
    pub(crate) fn idle() -> Arc<Self> {
        let (engine, mut commands) = Self::idle_with_commands();
        tokio::spawn(async move { while commands.recv().await.is_some() {} });
        engine
    }

    #[cfg(test)]
    pub(crate) fn idle_with_commands() -> (Arc<Self>, mpsc::Receiver<ToEngine>) {
        let (engine, incoming, mut messages) = Self::idle_with_queues();
        tokio::spawn(async move { while messages.recv().await.is_some() {} });
        (engine, incoming)
    }

    #[cfg(test)]
    pub(crate) fn idle_with_queues() -> (Arc<Self>, mpsc::Receiver<ToEngine>, mpsc::Receiver<String>)
    {
        let (commands, incoming) = mpsc::channel(COMMANDS);
        let (devtools, messages) = Devtools::idle();
        (
            Arc::new(Self {
                process: Some(42),
                devtools,
                address: String::new(),
                encodable: vec![Codec::H264, Codec::Hevc],
                commands,
                routes: Arc::default(),
                placed: watch::Sender::new(()),
                stopped: watch::Sender::new(false),
                kept: Mutex::new(Some(oneshot::channel().0)),
                downloads: PathBuf::new(),
                next_window: AtomicI64::new(1),
                next_page: AtomicI64::new(1),
                next_ask: AtomicI64::new(1),
            }),
            incoming,
            messages,
        )
    }

    pub(crate) fn devtools(&self) -> &Devtools {
        &self.devtools
    }

    pub(crate) fn encodable(&self) -> &[Codec] {
        &self.encodable
    }

    pub(crate) fn command_slot(&self) -> Option<mpsc::Permit<'_, ToEngine>> {
        self.commands.try_reserve().ok()
    }

    pub(crate) fn try_command(&self, command: ToEngine) -> bool {
        self.commands.try_send(command).is_ok()
    }

    pub(crate) fn latest_layer(&self, window: i64) -> Option<(u32, u32)> {
        self.routes().pending_layers.remove(&window)
    }

    pub(crate) fn latest_tabs(&self, window: i64) -> Vec<EngineTab> {
        let (tabs, behind) = {
            let mut routes = self.routes();
            let behind = routes.pending_tabs.remove(&window) && routes.behind.contains(&window);
            let tabs: Vec<EngineTab> = routes
                .last_tabs
                .iter()
                .filter(|tab| tab.window == window)
                .cloned()
                .collect();
            (tabs, behind)
        };
        // Pictures were dropped while this list waited, and the window may
        // keep its tab. Only a key frame can follow that gap.
        if behind {
            self.command(ToEngine::Keyframe { window });
        }
        tabs
    }

    pub(crate) fn command(&self, command: ToEngine) {
        match self.commands.try_send(command) {
            Err(mpsc::error::TrySendError::Full(command)) if command.must_arrive() => {
                let commands = self.commands.clone();
                tokio::spawn(async move { drop(commands.send(command).await) });
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                tracing::debug!("the browser's queue is full");
            }
            _ => {}
        }
    }

    pub(crate) fn stopped(&self) -> watch::Receiver<bool> {
        self.stopped.subscribe()
    }

    pub(crate) fn is_stopped(&self) -> bool {
        *self.stopped.borrow()
    }

    pub(crate) fn session_of(&self, target: &str) -> Option<String> {
        self.routes().session_of_target.get(target).cloned()
    }

    pub(crate) fn address(&self) -> &str {
        &self.address
    }

    pub(crate) fn placed(&self) -> watch::Receiver<()> {
        self.placed.subscribe()
    }

    pub(crate) fn window_of(&self, target: &str) -> Option<i64> {
        self.routes().targets.get(target).copied()
    }

    pub(crate) fn tab_of(&self, target: &str) -> Option<i64> {
        self.routes()
            .last_tabs
            .iter()
            .find(|tab| tab.target.as_deref() == Some(target))
            .map(|tab| tab.id)
    }

    pub(crate) fn active_target(&self, window: i64) -> Option<String> {
        self.routes()
            .last_tabs
            .iter()
            .find(|tab| tab.window == window && tab.selection.is_some())
            .and_then(|tab| tab.target.clone())
    }

    pub(crate) fn open_tab(self: &Arc<Self>, window: i64, address: &str) -> Option<Opening> {
        let permit = self.commands.try_reserve().ok()?;
        let ask = self.next_ask.fetch_add(1, Ordering::Relaxed);
        let (named, target) = watch::channel(None);
        self.routes().asked.insert(ask, named);
        permit.send(ToEngine::NewTab {
            window,
            address: address.to_owned(),
            ask: Some(ask),
        });
        Some(Opening {
            engine: Arc::clone(self),
            ask,
            target,
        })
    }

    pub(crate) fn tab_opened(&self, ask: i64, target: String) {
        if let Some(named) = self.routes().asked.remove(&ask) {
            drop(named.send(Some(target)));
        }
    }

    fn routes(&self) -> std::sync::MutexGuard<'_, Routes> {
        self.routes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn open_window(
        &self,
        address: &str,
        size: Size,
        events: mpsc::Sender<Event>,
    ) -> i64 {
        let window = self.next_window.fetch_add(1, Ordering::Relaxed);
        self.routes().windows.insert(window, events);
        self.command(ToEngine::OpenWindow {
            window,
            address: address.to_owned(),
            size,
        });
        window
    }

    pub(crate) async fn open_page(&self, width: u32, height: u32) -> Result<OpenedPage, Error> {
        let page = self.next_page.fetch_add(1, Ordering::Relaxed);
        let (named, target) = oneshot::channel();
        self.routes().opening.insert(page, named);
        let opening = DropGuard::new(page, |page| {
            self.routes().opening.remove(&page);
            self.command(ToEngine::ClosePage { page });
        });
        self.command(ToEngine::OpenPage {
            page,
            width,
            height,
        });
        let target = tokio::time::timeout(ATTACH_LIMIT, target).await;
        let Ok(Ok(target)) = target else {
            drop(opening);
            self.stop_if_idle().await;
            return Err(Error::Engine("the page did not open".to_owned()));
        };
        let Some(session) = self.attach(&target).await else {
            DropGuard::dismiss(opening);
            self.close_page(page, Some(&target)).await;
            return Err(Error::Engine("the page did not attach".to_owned()));
        };
        // Only the standalone document renderer needs permanent focus. In a
        // browser tab this would keep hidden pages visible and animating.
        self.devtools.send(
            "Emulation.setFocusEmulationEnabled",
            &json!({ "enabled": true }),
            Some(&session),
        );
        DropGuard::dismiss(opening);
        let (sender, events) = mpsc::unbounded_channel();
        self.routes().pages.insert(session.clone(), sender);
        Ok(OpenedPage {
            page,
            target,
            session,
            events,
        })
    }

    /// CEF's browser-wide auto-attach pauses popups and misses pages that the engine opens.
    fn attach_new(self: &Arc<Self>, tabs: &[EngineTab]) {
        let targets: Vec<String> = {
            let mut routes = self.routes();
            tabs.iter()
                .filter_map(|tab| tab.target.clone())
                .filter(|target| {
                    !routes.session_of_target.contains_key(target)
                        && routes.attaching.insert(target.clone())
                })
                .collect()
        };
        for target in targets {
            let engine = Arc::clone(self);
            tokio::spawn(async move {
                engine.attach(&target).await;
            });
        }
    }

    async fn attach(&self, target: &str) -> Option<String> {
        if let Some(session) = self.session_of(target) {
            self.routes().attaching.remove(target);
            return Some(session);
        }
        let answer = self
            .devtools
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target, "flatten": true }),
                None,
            )
            .await;
        let session = answer
            .ok()
            .and_then(|answer| answer["sessionId"].as_str().map(str::to_owned));
        if let Some(session) = &session {
            self.attached(&json!({ "sessionId": session, "targetInfo": { "targetId": target } }));
        }
        let mut routes = self.routes();
        routes.attaching.remove(target);
        if session.is_some() {
            routes.place();
        }
        drop(routes);
        self.placed.send_replace(());
        session
    }

    pub(crate) async fn close_page(&self, page: i64, target: Option<&str>) {
        self.forget_page(page, target);
        self.stop_if_idle().await;
    }

    pub(crate) fn forget_page(&self, page: i64, target: Option<&str>) {
        if let Some(session) = target.and_then(|target| self.session_of(target)) {
            self.routes().pages.remove(&session);
        }
        self.command(ToEngine::ClosePage { page });
    }

    fn page_of(&self, event: &devtools::Event) -> Option<mpsc::UnboundedSender<devtools::Event>> {
        self.routes().pages.get(event.session.as_deref()?).cloned()
    }

    pub(crate) async fn window_closed(&self, window: i64) {
        let last = {
            let mut routes = self.routes();
            routes.windows.remove(&window);
            routes.pending_layers.remove(&window);
            routes.pending_tabs.remove(&window);
            routes.behind.remove(&window);
            routes.windows.is_empty() && routes.pages.is_empty()
        };
        if last {
            self.stop().await;
        }
    }

    pub(crate) async fn stop_if_idle(&self) {
        let idle = {
            let routes = self.routes();
            routes.windows.is_empty() && routes.pages.is_empty()
        };
        if idle {
            self.stop().await;
        }
    }

    pub(crate) async fn stop(&self) {
        if self.is_stopped() {
            return;
        }
        let mut stopped = self.stopped();
        self.command(ToEngine::Quit);
        if tokio::time::timeout(QUIT_LIMIT, stopped.wait_for(|stopped| *stopped))
            .await
            .is_err()
        {
            tracing::warn!("the browser did not quit in time, so it is killed");
            drop(
                self.kept
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take(),
            );
        }
        self.stopped.send_replace(true);
    }

    pub(crate) fn download_path(&self, guid: &str) -> PathBuf {
        self.downloads.join(guid)
    }

    pub(crate) fn attached(&self, params: &Value) {
        let (Some(session), Some(target)) = (
            params["sessionId"].as_str(),
            params["targetInfo"]["targetId"].as_str(),
        ) else {
            return;
        };
        {
            let mut routes = self.routes();
            if let Some(previous) = routes
                .session_of_target
                .insert(target.to_owned(), session.to_owned())
            {
                if previous == session {
                    return;
                }
                // Ignore events and the eventual detach from the old session.
                routes.sessions.remove(&previous);
            }
            routes
                .sessions
                .insert(session.to_owned(), target.to_owned());
        }
        for (method, params) in [
            ("Page.enable", json!({})),
            (
                "Page.setInterceptFileChooserDialog",
                json!({ "enabled": true }),
            ),
            // Windowless CEF 158 opens an invisible WebAuthn modal that locks page input; suppress its UI.
            ("WebAuthn.enable", json!({ "enableUI": false })),
        ] {
            self.devtools.send(method, &params, Some(session));
        }
    }

    fn detached(&self, params: &Value) {
        let Some(session) = params["sessionId"].as_str() else {
            return;
        };
        let mut routes = self.routes();
        if let Some(target) = routes.sessions.remove(session) {
            routes.session_of_target.remove(&target);
        }
    }

    fn page_event(&self, event: devtools::Event) -> Option<(mpsc::Sender<Event>, Event)> {
        let session = event.session?;
        let (window, sender) = self.routes().sender_of_session(&session)?;
        let params = &event.params;
        let forwarded = match event.method.as_str() {
            "Page.fileChooserOpened" => Event::Chooser {
                session,
                node: params["backendNodeId"].as_i64()?,
                several: params["mode"] == "selectMultiple",
            },
            "Page.downloadWillBegin" => {
                let guid = params["guid"].as_str()?.to_owned();
                self.routes().downloads.insert(guid.clone(), window);
                Event::DownloadBegan {
                    guid,
                    name: params["suggestedFilename"].as_str()?.to_owned(),
                }
            }
            _ => return None,
        };
        Some((sender, forwarded))
    }

    fn download_progress(&self, params: &Value) -> Option<(mpsc::Sender<Event>, Event)> {
        let guid = params["guid"].as_str()?;
        let state = params["state"].as_str()?;
        if state == "inProgress" {
            return None;
        }
        let sender = {
            let mut routes = self.routes();
            let window = routes.downloads.remove(guid)?;
            routes.windows.get(&window)?.clone()
        };
        Some((
            sender,
            Event::DownloadEnded {
                guid: guid.to_owned(),
                done: state == "completed",
            },
        ))
    }

    fn deliver_frame(&self, frame: EncodedFrame) {
        let window = frame.window;
        let tile = frame.picture.is_tile();
        let sender = {
            let mut routes = self.routes();
            if routes.pending_tabs.contains(&window) {
                // A later delta would miss this picture. `latest_tabs` asks
                // for the key frame once the window has read its tabs.
                if !frame.still && !tile {
                    routes.behind.insert(window);
                }
                return;
            }
            if frame.still {
                if let Some(sender) = routes.windows.get(&window) {
                    drop(sender.try_send(Event::Still(frame.picture)));
                }
                return;
            }
            if frame.picture.kind == FrameKind::Key {
                routes.behind.remove(&window);
            } else if routes.behind.contains(&window) {
                return;
            }
            routes.windows.get(&window).cloned()
        };
        let Some(sender) = sender else {
            return;
        };
        if sender.try_send(Event::Frame(frame)).is_err()
            && !tile
            && self.routes().behind.insert(window)
        {
            tracing::debug!(window, "a window is behind, so it waits for a key frame");
            self.command(ToEngine::Keyframe { window });
        }
    }

    fn to_window(&self, window: i64, event: Event) -> Vec<(mpsc::Sender<Event>, Event)> {
        let sender = self.routes().windows.get(&window).cloned();
        sender.map_or_default(|sender| vec![(sender, event)])
    }

    fn report(&self, report: Report) -> Vec<(mpsc::Sender<Event>, Event)> {
        let said = match report {
            Report::Frame(frame) => {
                self.deliver_frame(frame);
                return Vec::new();
            }
            Report::Sound(sound, at) => {
                let routes = self.routes();
                if !routes.pending_tabs.contains(&sound.window)
                    && let Some(sender) = routes.windows.get(&sound.window)
                    // This queue also holds input and video. Reserve room for
                    // them, but apply the audio limit only in listener mailboxes.
                    && sender.capacity() > sender.max_capacity() / 2
                {
                    drop(sender.try_send(Event::Sound(sound.packet, at)));
                }
                return Vec::new();
            }
            Report::Said(said) => said,
        };
        let to_tab = |tab: i64, event: Event| {
            self.routes()
                .sender_of_tab(tab)
                .map_or_default(|sender| vec![(sender, event)])
        };
        match said {
            FromEngine::Encodes { .. } => Vec::new(),
            FromEngine::Failed { window, problem } => {
                tracing::warn!(%problem, "the capture stopped");
                self.to_window(window, Event::CaptureFailed)
            }
            FromEngine::Layer {
                window,
                context,
                revision,
            } => {
                // Only one wakeup per window can be waiting for queue space.
                // Older descriptors may have been closed before it gets there.
                let mut routes = self.routes();
                if routes.windows.contains_key(&window)
                    && routes
                        .pending_layers
                        .insert(window, (context, revision))
                        .is_none()
                {
                    vec![(routes.windows[&window].clone(), Event::RefreshLayer)]
                } else {
                    Vec::new()
                }
            }
            FromEngine::NoLayer { window, problem } => {
                tracing::warn!(%problem, "the browser's views take video");
                self.to_window(window, Event::NoLayer)
            }
            FromEngine::Shape { tab, shape } => to_tab(tab, Event::Shape(shape)),
            FromEngine::Menu {
                tab,
                frame,
                menu,
                items,
            } => to_tab(
                tab,
                Event::Menu {
                    tab,
                    frame,
                    menu,
                    items,
                },
            ),
            FromEngine::Context {
                tab,
                selection,
                link,
            } => to_tab(tab, Event::Context { selection, link }),
            FromEngine::Copied { tab, text } => to_tab(tab, Event::Copied(text)),
            FromEngine::Icon { tab, png } => to_tab(tab, Event::Icon { tab, png }),
            FromEngine::Dialog { tab, dialog } => to_tab(tab, Event::Dialog { tab, dialog }),
            FromEngine::DialogClosed { tab } => to_tab(tab, Event::DialogClosed { tab }),
            FromEngine::Tabs { tabs, .. } => {
                {
                    let mut routes = self.routes();
                    routes.last_tabs = tabs;
                    routes.place();
                }
                self.placed.send_replace(());
                Vec::new()
            }
            FromEngine::PageOpened { page, target } => {
                let named = self.routes().opening.remove(&page);
                if let Some(named) = named {
                    drop(named.send(target));
                }
                Vec::new()
            }
            FromEngine::TabOpened { ask, target } => {
                self.tab_opened(ask, target);
                Vec::new()
            }
        }
    }
}

async fn follow(
    engine: Arc<Engine>,
    mut events: mpsc::UnboundedReceiver<devtools::Event>,
    mut reports: mpsc::Receiver<Report>,
    mut adblock: watch::Receiver<AdblockConfig>,
) {
    let mut reporting = true;
    loop {
        let deliveries = tokio::select! {
            event = events.recv() => {
                let Some(event) = event else { break };
                match event.method.as_str() {
                    "Target.attachedToTarget" => {
                        engine.attached(&event.params);
                        Vec::new()
                    }
                    "Target.detachedFromTarget" => {
                        engine.detached(&event.params);
                        Vec::new()
                    }
                    "Browser.downloadProgress" => {
                        engine.download_progress(&event.params).into_iter().collect()
                    }
                    _ => match engine.page_of(&event) {
                        Some(page) => {
                            drop(page.send(event));
                            Vec::new()
                        }
                        None => engine.page_event(event).into_iter().collect(),
                    },
                }
            }
            report = reports.recv(), if reporting => {
                if report.is_none() {
                    reporting = false;
                }
                if let Some(Report::Said(FromEngine::Tabs { tabs, .. })) = &report {
                    engine.attach_new(tabs);
                }
                report.map_or_default(|report| engine.report(report))
            }
            Ok(()) = adblock.changed() => {
                let config = adblock.borrow_and_update().clone();
                engine.command(ToEngine::Adblock {
                    enabled: config.enabled,
                    excluded: config.excluded,
                });
                Vec::new()
            }
        };
        for (sender, event) in deliveries {
            deliver(sender, event);
        }
    }
    engine.stopped.send_replace(true);
}

fn deliver(sender: mpsc::Sender<Event>, event: Event) {
    match sender.try_send(event) {
        Err(mpsc::error::TrySendError::Full(event)) if event.must_arrive() => {
            tokio::spawn(async move { drop(sender.send(event).await) });
        }
        Err(mpsc::error::TrySendError::Full(_)) => {
            tracing::debug!("a window is behind, so it misses an event of its page");
        }
        _ => {}
    }
}

fn arguments(
    profile: &Path,
    link: &Path,
    port: u16,
    system_keychain: bool,
    privacy: &Privacy,
) -> Vec<String> {
    let mut arguments = vec![
        format!("--kodosi-profile={}", profile.display()),
        format!("--kodosi-link={}", link.display()),
        format!("--kodosi-debug-port={port}"),
        format!("--disable-features={}", features_off(privacy).join(",")),
        // Windowless CEF cannot show WebAuthn prompts; hide PublicKeyCredential so sites offer other 2FA methods.
        "--disable-blink-features=WebAuth".to_owned(),
    ];
    if !privacy.cross_site_cookies {
        arguments.push("--enable-features=ForceThirdPartyCookieBlockingEnabled".to_owned());
    }
    if !system_keychain {
        arguments.extend([
            "--use-mock-keychain".to_owned(),
            "--password-store=basic".to_owned(),
        ]);
    }
    arguments
}

fn features_off(privacy: &Privacy) -> Vec<&'static str> {
    // FedCm crashes Alloy-style CEF 158 via null BrowserWindowInterface (CEF #4373).
    let mut features = vec!["AimEnabled", "FedCm", "PreconnectToSearch"];
    if !privacy.form_predictions {
        features.push("AutofillServerCommunication");
    }
    features
}

/// Passing a host-chosen debug port keeps `navigator.webdriver` false.
async fn free_port() -> Result<u16, Error> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    Ok(listener.local_addr()?.port())
}

async fn wait_for_address(port: u16, process: &mut Child) -> Result<String, Error> {
    let output = process
        .stderr
        .take()
        .ok_or_else(|| Error::Engine("the program has no error output".to_owned()))?;
    let mut output = BufReader::new(output);
    let address = tokio::time::timeout(START_LIMIT, async {
        let mut line = Vec::new();
        while output.read_until(b'\n', &mut line).await? > 0 {
            if let Some(address) = debug_address(&String::from_utf8_lossy(&line), port) {
                return Ok(address);
            }
            line.clear();
        }
        Err(Error::Engine(ended(process.wait().await?)))
    })
    .await
    .map_err(|_| Error::Engine("the debug port did not answer".to_owned()))??;
    tokio::spawn(async move { tokio::io::copy(&mut output, &mut tokio::io::sink()).await });
    Ok(address)
}

/// A port probe could reach a process that bound the port first, so the address comes from stderr.
fn debug_address(line: &str, port: u16) -> Option<String> {
    let address = line.trim().strip_prefix("DevTools listening on ")?;
    let browser = ["127.0.0.1", "[::1]"]
        .into_iter()
        .find_map(|host| address.strip_prefix(&format!("ws://{host}:{port}/devtools/browser/")))?;
    (!browser.is_empty()
        && browser
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
    .then(|| address.to_owned())
}

fn ended(status: std::process::ExitStatus) -> String {
    if status.code() == Some(crate::link::AS_ROOT) {
        "it does not run as root, because Chromium's sandbox needs a normal user. Run Kodosi as a normal user.".to_owned()
    } else {
        format!("the program ended: {status}")
    }
}

fn keep(mut process: Child, released: oneshot::Receiver<()>) {
    tokio::spawn(async move {
        tokio::select! {
            _ = process.wait() => {}
            _ = released => {}
        }
    });
}

/// Resolve the installed program exactly as the launcher does, including macOS app bundles.
pub fn engine_executable(engine: &Path) -> PathBuf {
    if cfg!(target_os = "macos")
        && engine
            .extension()
            .is_some_and(|extension| extension == "app")
    {
        engine.join(BUNDLE_PROGRAM)
    } else {
        engine.to_path_buf()
    }
}

fn launch(engine: &Path, arguments: &[String]) -> Result<Child, Error> {
    Command::new(engine_executable(engine))
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| Error::Engine(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tab_replies_can_arrive_before_the_driver_waits_and_abandoned_requests_are_removed() {
        let (engine, _commands) = Engine::idle_with_commands();
        let abandoned = engine.open_tab(1, "about:blank").unwrap();
        let kept = engine.open_tab(1, "about:blank").unwrap();
        let obsolete = abandoned.ask;
        drop(abandoned);
        assert_eq!(engine.routes().asked.len(), 1);
        engine.tab_opened(obsolete, "ignored".into());
        engine.tab_opened(kept.ask, "ours".into());
        assert_eq!(kept.wait().await.as_deref(), Some("ours"));
        assert!(engine.routes().asked.is_empty());
    }

    #[tokio::test]
    async fn a_burst_of_window_events_keeps_room_for_sound_in_order() {
        let engine = Engine::idle();
        let (sender, mut events) = mpsc::channel(32);
        for _ in 0..stream::sound::MAX_QUEUED {
            sender.try_send(Event::Answered).unwrap();
        }
        engine.routes().windows.insert(1, sender);
        let sound = crate::link::EncodedSound {
            window: 1,
            packet: stream::sound::Packet {
                stream: 7,
                number: 1,
                opus: bytes::Bytes::from_static(b"sound"),
            },
        };
        drop(engine.report(Report::Sound(sound, std::time::Instant::now())));
        for _ in 0..stream::sound::MAX_QUEUED {
            assert!(matches!(events.try_recv(), Ok(Event::Answered)));
        }
        assert!(matches!(events.try_recv(), Ok(Event::Sound(packet, _)) if packet.stream == 7));
    }

    #[tokio::test]
    async fn a_blocked_window_only_wakes_once_for_the_latest_mapping() {
        let engine = Engine::idle();
        let (sender, mut queue) = mpsc::channel(1);
        sender.try_send(Event::Answered).unwrap();
        engine.routes().windows.insert(1, sender);
        let mut wakes = 0;
        for revision in 1..=25 {
            let updates = engine.report(Report::Said(FromEngine::Layer {
                window: 1,
                context: 7,
                revision,
            }));
            wakes += updates.len();
            for (sender, event) in updates {
                deliver(sender, event);
            }
        }
        assert_eq!(wakes, 1);
        assert!(matches!(queue.recv().await, Some(Event::Answered)));
        assert!(matches!(queue.recv().await, Some(Event::RefreshLayer)));
        assert_eq!(engine.latest_layer(1), Some((7, 25)));
        assert_eq!(engine.latest_layer(1), None);
    }

    #[tokio::test]
    async fn a_full_window_gets_one_fresh_tab_list_without_stalling_a_second_window() {
        let engine = Engine::idle();
        let (slow, mut waiting) = mpsc::channel(1);
        let (fast, mut reading) = mpsc::channel(1);
        slow.try_send(Event::Answered).unwrap();
        engine.routes().windows.extend([(1, slow), (2, fast)]);
        for id in 1..=20 {
            let tabs = vec![EngineTab {
                window: 1,
                id,
                target: None,
                title: String::new(),
                address: String::new(),
                selection: Some(1),
                loading: false,
                blocked: 0,
            }];
            engine.report(Report::Said(FromEngine::Tabs { tabs }));
            assert!(matches!(reading.try_recv(), Ok(Event::Tabs { .. })));
        }
        assert!(matches!(waiting.recv().await, Some(Event::Answered)));
        assert!(matches!(waiting.recv().await, Some(Event::RefreshTabs)));
        let tabs = engine.latest_tabs(1);
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].id, 20);
        assert!(engine.routes().pending_tabs.is_empty());
    }

    #[tokio::test]
    async fn a_picture_dropped_behind_a_waiting_tab_list_is_followed_by_a_key_frame() {
        let (engine, mut commands) = Engine::idle_with_commands();
        let (sender, mut events) = mpsc::channel(1);
        sender.try_send(Event::Answered).unwrap();
        engine.routes().windows.insert(1, sender);
        drop(engine.report(Report::Said(FromEngine::Tabs { tabs: Vec::new() })));
        let picture = |kind: FrameKind| {
            Report::Frame(EncodedFrame {
                window: 1,
                still: false,
                picture: stream::Encoded {
                    codec: Codec::H264,
                    detail: None,
                    kind,
                    mark: None,
                    region: None,
                    data: bytes::Bytes::from_static(b"\0\0\0\x01picture"),
                },
            })
        };
        drop(engine.report(picture(FrameKind::Key)));
        assert!(matches!(events.recv().await, Some(Event::Answered)));
        assert!(matches!(events.recv().await, Some(Event::RefreshTabs)));
        assert!(commands.try_recv().is_err());
        drop(engine.latest_tabs(1));
        assert!(matches!(
            commands.try_recv(),
            Ok(ToEngine::Keyframe { window: 1 })
        ));
        drop(engine.report(picture(FrameKind::Delta)));
        assert!(events.try_recv().is_err());
        drop(engine.report(picture(FrameKind::Key)));
        assert!(matches!(
            events.try_recv(),
            Ok(Event::Frame(sent)) if sent.picture.kind == FrameKind::Key
        ));
    }

    #[tokio::test]
    async fn permanent_focus_is_reserved_for_the_standalone_renderer() {
        let (engine, mut commands, mut messages) = Engine::idle_with_queues();
        for id in ["tab", "document"] {
            engine.attached(&json!({ "sessionId": id, "targetInfo": { "targetId": id } }));
        }
        let (opened, ()) = tokio::join!(engine.open_page(640, 480), async {
            let Some(ToEngine::OpenPage { page, .. }) = commands.recv().await else {
                panic!("expected a new document page");
            };
            drop(engine.report(Report::Said(FromEngine::PageOpened {
                page,
                target: "document".into(),
            })));
        });
        let document = opened.unwrap();
        let mut focused = Vec::new();
        while let Ok(message) = messages.try_recv() {
            let request: Value = serde_json::from_str(&message).unwrap();
            if request["method"] == "Emulation.setFocusEmulationEnabled"
                && request["params"]["enabled"] == true
            {
                focused.push(request["sessionId"].as_str().unwrap().to_owned());
            }
        }
        assert_eq!(focused, [document.session]);
    }

    #[tokio::test]
    async fn detaching_an_old_page_session_keeps_the_replacement_attached() {
        let engine = Engine::idle();
        for id in ["first", "second"] {
            engine.attached(&json!({"sessionId":id,"targetInfo":{"targetId":"tab"}}));
        }
        engine.detached(&json!({"sessionId":"first"}));
        assert_eq!(engine.session_of("tab").as_deref(), Some("second"));
        engine.detached(&json!({"sessionId":"second"}));
        assert!(engine.session_of("tab").is_none());
    }

    #[test]
    fn only_the_engine_line_for_its_own_port_gives_the_debug_address() {
        for host in ["127.0.0.1", "[::1]"] {
            for port in [1_u16, 80, 34387, u16::MAX] {
                let address = format!(
                    "ws://{host}:{port}/devtools/browser/e81b9d87-9ad6-4c2b-8509-7f09dc467d48"
                );
                let line = format!("DevTools listening on {address}\n");
                assert_eq!(debug_address(&line, port).as_ref(), Some(&address));
                for bit in 0..u16::BITS {
                    assert_eq!(debug_address(&line, port ^ (1 << bit)), None);
                }
                for extra in ["/page", "?x=1", "#fragment", "@peer", " more"] {
                    assert_eq!(
                        debug_address(&format!("{}{extra}", line.trim_end()), port),
                        None
                    );
                }
            }
        }
        for other in [
            "DevTools listening on ws://10.0.0.1:34387/devtools/browser/e81b9d87",
            "DevTools listening on ws://127.0.0.1:34387/devtools/page/e81b9d87",
            "DevTools listening on ws://127.0.0.1:34387/devtools/browser/e81b9d87?x=1",
            "DevTools listening on ws://127.0.0.1:34387/devtools/browser/",
            "[WARNING] ws://127.0.0.1:34387/devtools/browser/e81b9d87",
        ] {
            assert_eq!(debug_address(other, 34387), None, "{other}");
        }
    }

    #[test]
    fn a_profile_that_is_thrown_away_keeps_its_key_out_of_the_system_keychain() {
        for system_keychain in [true, false] {
            let options = arguments(
                Path::new("/p"),
                Path::new("/p/link.json"),
                9000,
                system_keychain,
                &Privacy::default(),
            );
            for flag in ["--use-mock-keychain", "--password-store=basic"] {
                assert_eq!(options.iter().any(|arg| arg == flag), !system_keychain);
            }
        }
    }
}
