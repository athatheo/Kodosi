use std::{
    collections::HashSet,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::Duration,
};

use documents_cli::Command;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};
use uuid::Uuid;

use super::{
    BROWSER_PIPE, BrowserAct, Canvas, CanvasAnswer, CanvasBrowser, CanvasOpen, CanvasRequest,
    CanvasScreen, PipeEnds, SCREEN_PIPE, ScreenShown, attach,
    browser::{self, Browser, Places, Session},
    engine::BrowserHost,
    files::{self, Files, Showing, Stamp, key_of},
    render,
    screen::ScreenHost,
};
use crate::documents::{DocumentAction, DocumentHost, RenderArguments};
use crate::terminal::SentFile;
use crate::text::Text;

const JOBS: usize = 64;
const CHECK: Duration = Duration::from_secs(1);

type Reply = oneshot::Sender<Result<CanvasAnswer, Text>>;
type ShowReply = oneshot::Sender<Result<ShowResult, Text>>;

pub(crate) struct ShowResult {
    pub(crate) answer: CanvasAnswer,
    pub(crate) files: Vec<(String, String)>,
}

#[derive(Clone)]
pub(crate) struct CanvasServices {
    data_root: PathBuf,
    pub(crate) documents: DocumentHost,
    pub(crate) browsers: Arc<BrowserHost>,
    pub(crate) agent_browser: PathBuf,
    pub(crate) screen: ScreenHost,
    pub(crate) desktop: crate::desktop::Desktop,
}

impl CanvasServices {
    pub(crate) fn new(
        data_root: &Path,
        isolated: bool,
        screen_owner: watch::Receiver<Option<String>>,
    ) -> Self {
        let screen = ScreenHost::new(data_root, screen_owner);
        Self {
            data_root: data_root.to_owned(),
            documents: DocumentHost::new(data_root),
            browsers: BrowserHost::new(data_root, isolated),
            agent_browser: browser::agent_browser(),
            desktop: crate::desktop::Desktop::new(data_root, screen.clone()),
            screen,
        }
    }

    pub(crate) async fn close(&self) {
        if let Some(stopped) = self.desktop.revoke() {
            stopped.cancelled().await;
        }
        self.documents.close().await;
        self.browsers.close().await;
        self.screen.close().await;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedCanvas {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen: bool,
}

enum Job {
    Show {
        show: Show,
        reply: ShowReply,
    },
    Browse {
        folder: PathBuf,
        arguments: Vec<String>,
        session: String,
        agent: Option<String>,
        reply: Reply,
    },
    Request {
        request: CanvasRequest,
        reply: Reply,
    },
    Attach {
        file: SentFile,
        page: bool,
        reply: oneshot::Sender<Result<String, Text>>,
    },
    Render {
        file: PathBuf,
        out: Option<PathBuf>,
        viewer: documents::Viewer,
        documents: DocumentHost,
        reply: Reply,
    },
    Watch {
        viewer: shared_browser::Viewer,
        reply: oneshot::Sender<Result<PipeEnds, Text>>,
    },
    Downloaded {
        path: PathBuf,
    },
    LastTabClosed {
        browser: Weak<Browser>,
    },
    Restarted {
        browser: Weak<Browser>,
    },
    FocusBrowser,
    Edited {
        path: PathBuf,
    },
    Restore {
        saved: SavedCanvas,
        from: Uuid,
    },
    End {
        remove: bool,
        reply: oneshot::Sender<()>,
    },
}

pub(crate) struct Show {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) address: Option<String>,
    pub(crate) browser_as_it_is: bool,
    pub(crate) screen: Option<ScreenShown>,
    pub(crate) folder: PathBuf,
    pub(crate) session: String,
    pub(crate) agent: Option<String>,
}

#[derive(Clone)]
pub(crate) struct CanvasHandle {
    jobs: mpsc::Sender<Job>,
    state: watch::Receiver<Canvas>,
    saved: watch::Sender<SavedCanvas>,
    folder: watch::Sender<PathBuf>,
    pub(crate) desktop: crate::desktop::Session,
    documents: DocumentHost,
    screen: ScreenHost,
}

impl CanvasHandle {
    pub(crate) fn spawn(id: Uuid, pages: &Path, services: CanvasServices) -> Self {
        let (jobs, receiver) = mpsc::channel(JOBS);
        let (published, state) = watch::channel(Canvas::default());
        let saved = watch::Sender::new(SavedCanvas::default());
        let (folder, current_folder) = watch::channel(PathBuf::new());
        let desktop = services.desktop.session();
        let actor = Actor {
            id,
            data_root: services.data_root,
            jobs: receiver,
            published,
            saved: saved.clone(),
            stamp: Stamp::default(),
            files: Files::new(pages),
            folder: current_folder,
            own_jobs: jobs.downgrade(),
            sharing: desktop.sharing(),
            desktop: desktop.clone(),
            desktop_revision: desktop.subscribe(),
            documents: services.documents.clone(),
            browsers: services.browsers,
            agent_browser: services.agent_browser,
            browser: None,
            screen: services.screen.clone(),
            watchable: services.screen.watchable(),
            available: services.screen.availability(),
            screen_shown: false,
            screen_back: false,
            open: None,
            change: None,
            home: kodosi_os::fs::home_dir()
                .ok()
                .and_then(|home| home.into_os_string().into_string().ok())
                .unwrap_or_default(),
        };
        tokio::spawn(actor.run());
        Self {
            jobs,
            state,
            saved,
            folder,
            desktop,
            documents: services.documents,
            screen: services.screen,
        }
    }

    pub(crate) fn set_shared(&self, shared: bool) {
        self.desktop.set_shared(shared);
    }

    #[cfg(test)]
    pub(crate) fn is_shared(&self) -> bool {
        *self.desktop.sharing().borrow()
    }

    pub(crate) fn moved_to(&self, folder: PathBuf) {
        self.folder.send_replace(folder);
    }

    pub(crate) fn state(&self) -> watch::Receiver<Canvas> {
        self.state.clone()
    }

    pub(crate) fn screen_availability(&self) -> watch::Receiver<bool> {
        self.screen.availability()
    }

    pub(crate) fn current(&self) -> Option<Canvas> {
        Some(self.state.borrow().clone()).filter(|canvas| !canvas.is_empty())
    }

    pub(crate) fn saved(&self) -> SavedCanvas {
        self.saved.borrow().clone()
    }

    pub(crate) fn shows(&self, file: &Path) -> bool {
        self.saved
            .borrow()
            .paths
            .iter()
            .any(|path| Path::new(path) == file)
    }

    pub(crate) async fn show(&self, show: Show) -> Result<ShowResult, Text> {
        self.ask(|reply| Job::Show { show, reply }).await
    }

    pub(crate) async fn take_off(&self, file: &Path) -> Result<CanvasAnswer, Text> {
        self.request(CanvasRequest::Remove {
            keys: vec![key_of(file)],
        })
        .await
    }

    pub(crate) async fn browse(
        &self,
        folder: PathBuf,
        arguments: Vec<String>,
        session: String,
        agent: Option<String>,
    ) -> Result<CanvasAnswer, Text> {
        self.ask(|reply| Job::Browse {
            folder,
            arguments,
            session,
            agent,
            reply,
        })
        .await
    }

    pub(crate) async fn document(
        &self,
        key: &str,
        view: String,
        person: String,
        name: String,
        local: bool,
    ) -> Result<PipeEnds, Text> {
        if key == crate::desktop::WINDOW_PIPE && local {
            return self
                .desktop
                .watch(crate::desktop::Viewer::Local, person, name)
                .await;
        }
        if key == SCREEN_PIPE {
            if local {
                return Err(text!(
                    "Only the other devices of this computer's owner watch its screen."
                ));
            }
            if self.state.borrow().screen.is_none() {
                return Err(text!("This computer's screen is not on the canvas."));
            }
            let viewer = shared_browser::Viewer {
                id: view,
                person,
                name,
                local: false,
            };
            return self.screen.watch(viewer).await;
        }
        if key == BROWSER_PIPE {
            let (reply, answer) = oneshot::channel();
            let viewer = shared_browser::Viewer {
                id: view,
                person,
                name,
                local,
            };
            self.jobs
                .try_send(Job::Watch { viewer, reply })
                .map_err(|_| busy())?;
            return answer
                .await
                .unwrap_or_else(|_| Err(text!("The session of this canvas closed.")));
        }
        let shown = self
            .state
            .borrow()
            .items
            .iter()
            .any(|item| item.key == key && item.view.is_some());
        if !shown {
            return Err(text!("This file is not on the canvas."));
        }
        let viewer = documents::Viewer {
            id: person,
            name,
            can_edit: true,
        };
        self.documents.open(Path::new(key), viewer).await
    }

    pub(crate) async fn document_command(
        &self,
        agent: Option<String>,
        session: String,
        folder: PathBuf,
        arguments: Vec<String>,
    ) -> CanvasAnswer {
        let name = agent.unwrap_or_else(|| "Agent".to_owned());
        let viewer = documents::Viewer {
            id: format!("agent-{session}-{name}"),
            name,
            can_edit: true,
        };
        let command = match crate::documents::parse(arguments) {
            Ok(DocumentAction::Edit(command)) => command.rooted(&folder),
            Ok(DocumentAction::Render(parsed)) => {
                return self.render(viewer, &folder, parsed).await;
            }
            Err(usage) => {
                return CanvasAnswer::Text {
                    text: usage.render().to_string(),
                    code: usage.exit_code(),
                };
            }
        };
        let created = match &command {
            Command::New(new) => Some((new.file.clone(), new.from.clone())),
            _ => None,
        };
        let edited = match &command {
            Command::Apply(apply) => Some(apply.file.clone()),
            _ => None,
        };
        let mut answer = self.documents.run(&viewer, command).await;
        if let (Some((path, from)), CanvasAnswer::Text { text, code: 0 }) = (created, &mut answer) {
            let shown = path.strip_prefix(&folder).unwrap_or(&path).display();
            if !text.ends_with('\n') {
                text.push('\n');
            }
            let _ = write!(text, "Run `kodosi show {shown}` to open it on the canvas.");
            if let Some(source) = from {
                let source_key = key_of(&kodosi_os::fs::canonicalize(&source).unwrap_or(source));
                let on_canvas = self
                    .state
                    .borrow()
                    .items
                    .iter()
                    .find(|item| item.key == source_key)
                    .map(|item| item.name.clone());
                if let Some(name) = on_canvas {
                    let _ = write!(text, " ({name} is still on the canvas.)");
                }
            }
            text.push('\n');
        }
        if let (Some(path), CanvasAnswer::Text { code: 0, .. }) = (edited, &answer) {
            drop(self.jobs.try_send(Job::Edited { path }));
        }
        answer
    }

    async fn render(
        &self,
        viewer: documents::Viewer,
        folder: &Path,
        parsed: RenderArguments,
    ) -> CanvasAnswer {
        let file = folder.join(parsed.file);
        let out = parsed.out.map(|out| folder.join(out));
        let viewer = documents::Viewer {
            can_edit: false,
            ..viewer
        };
        let documents = self.documents.clone();
        self.ask(|reply| Job::Render {
            file,
            out,
            viewer,
            documents,
            reply,
        })
        .await
        .unwrap_or_else(|problem| CanvasAnswer::Text {
            text: format!("{problem}\n"),
            code: 1,
        })
    }

    pub(crate) async fn request(&self, request: CanvasRequest) -> Result<CanvasAnswer, Text> {
        if let CanvasRequest::Desktop { intent } = request {
            return Ok(self
                .desktop
                .owner(crate::desktop::Viewer::Local, intent)
                .await);
        }
        self.ask(|reply| Job::Request { request, reply }).await
    }

    pub(crate) async fn attach(&self, file: SentFile, page: bool) -> Result<String, Text> {
        self.ask(|reply| Job::Attach { file, page, reply }).await
    }

    pub(crate) fn restore(&self, saved: SavedCanvas, from: Uuid) {
        self.saved.send_replace(saved.clone());
        drop(self.jobs.try_send(Job::Restore { saved, from }));
    }

    pub(crate) fn end(&self, remove: bool) -> impl Future<Output = ()> + use<> {
        self.desktop.close();
        let jobs = self.jobs.clone();
        async move {
            let (reply, done) = oneshot::channel();
            if jobs.send(Job::End { remove, reply }).await.is_ok() {
                drop(done.await);
            }
        }
    }

    async fn ask<T>(
        &self,
        job: impl FnOnce(oneshot::Sender<Result<T, Text>>) -> Job,
    ) -> Result<T, Text> {
        let (reply, answer) = oneshot::channel();
        self.jobs.try_send(job(reply)).map_err(|_| busy())?;
        answer
            .await
            .unwrap_or_else(|_| Err(text!("The session of this canvas closed.")))
    }
}

struct Actor {
    id: Uuid,
    data_root: PathBuf,
    jobs: mpsc::Receiver<Job>,
    published: watch::Sender<Canvas>,
    saved: watch::Sender<SavedCanvas>,
    stamp: Stamp,
    files: Files,
    folder: watch::Receiver<PathBuf>,
    own_jobs: mpsc::WeakSender<Job>,
    sharing: watch::Receiver<bool>,
    desktop: crate::desktop::Session,
    desktop_revision: watch::Receiver<Option<u64>>,
    documents: DocumentHost,
    browsers: Arc<BrowserHost>,
    agent_browser: PathBuf,
    browser: Option<(Arc<Browser>, watch::Receiver<CanvasBrowser>)>,
    screen: ScreenHost,
    watchable: watch::Receiver<bool>,
    available: watch::Receiver<bool>,
    screen_shown: bool,
    screen_back: bool,
    open: Option<CanvasOpen>,
    change: Option<CanvasOpen>,
    home: String,
}

impl Actor {
    async fn run(mut self) {
        let mut check = tokio::time::interval(CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                job = self.jobs.recv() => match job {
                    Some(Job::End { remove, reply }) => {
                        self.end(remove).await;
                        let _ = reply.send(());
                        return;
                    }
                    Some(job) => self.handle(job).await,
                    None => {
                        self.desktop.close();
                        self.end(false).await;
                        return;
                    }
                },
                Ok(()) = self.desktop_revision.changed() => {
                    let revision = *self.desktop_revision.borrow_and_update();
                    self.published.send_if_modified(|canvas| {
                        std::mem::replace(&mut canvas.desktop_revision, revision) != revision
                    });
                }
                changed = self.sharing.changed() => {
                    if changed.is_ok() && let Some(browser) = self.existing() {
                        tokio::spawn(async move { browser.change_profile().await });
                    }
                }
                changed = self.watchable.changed() => {
                    if changed.is_ok() {
                        self.publish();
                    }
                }
                changed = self.available.changed(), if self.screen_back => {
                    if changed.is_ok() {
                        self.bring_back_screen();
                        self.publish();
                    }
                }
                _ = check.tick(), if !self.files.is_empty() => {
                    let checked = self.files.check(&self.stamp).await;
                    if let Some(key) = checked.changed.into_iter().next() {
                        self.change = Some(self.mark(key));
                    }
                    if checked.any {
                        self.publish();
                    }
                }
                changed = async {
                    match &mut self.browser {
                        Some((_, state)) => state.changed().await,
                        None => std::future::pending().await,
                    }
                } => {
                    if changed.is_err() {
                        self.browser = None;
                    }
                    self.publish();
                }
            }
        }
    }

    fn publish(&self) {
        let (paths, preferred) = self.files.saved();
        self.saved.send_replace(SavedCanvas {
            paths,
            preferred,
            browser: self
                .browser
                .as_ref()
                .and_then(|(browser, _)| browser.page()),
            screen: self.screen_shown || self.screen_back,
        });
        let shows = |mark: &&CanvasOpen| match mark.key.as_str() {
            BROWSER_PIPE => self.browser.is_some(),
            SCREEN_PIPE => self.screen_shown,
            key => self.files.contains(key),
        };
        let canvas = Canvas {
            sequence: self.stamp.now(),
            desktop_revision: *self.desktop_revision.borrow(),
            items: self.files.items(),
            browser: self
                .browser
                .as_ref()
                .map(|(_, state)| state.borrow().clone()),
            screen: self.screen_shown.then(|| CanvasScreen {
                shared: *self.watchable.borrow(),
            }),
            open: self.open.as_ref().filter(shows).cloned(),
            change: self.change.as_ref().filter(shows).cloned(),
            home: self.home.clone(),
        };
        self.published.send_if_modified(|current| {
            if *current == canvas {
                false
            } else {
                *current = canvas;
                true
            }
        });
    }

    async fn handle(&mut self, job: Job) {
        match job {
            Job::Show { show, reply } => self.show(show, reply).await,
            Job::Browse {
                folder,
                arguments,
                session,
                agent,
                reply,
            } => {
                let starts = self.browser.is_none();
                if let Some(missing) = browser::missing(&self.agent_browser).filter(|_| starts) {
                    drop(reply.send(Err(missing)));
                    return;
                }
                let browser = self.browser();
                if !browser::is_highlight(&arguments) {
                    self.change = Some(self.mark(BROWSER_PIPE.to_owned()));
                    self.publish();
                } else if starts {
                    self.publish();
                }
                tokio::spawn(async move {
                    drop(reply.send(browser.run(folder, arguments, &session, agent).await));
                });
            }
            Job::Request { request, reply } => self.request(request, reply).await,
            Job::Attach { file, page, reply } => {
                let answer = self.attach(file, page).await;
                drop(reply.send(answer));
            }
            Job::Render {
                file,
                out,
                viewer,
                documents,
                reply,
            } => {
                let host = Arc::clone(&self.browsers);
                let out = out.unwrap_or_else(|| pictures(&self.data_root, self.id));
                let profile = if *self.sharing.borrow() {
                    self.id.to_string()
                } else {
                    browser::KEPT_PROFILE.to_owned()
                };
                tokio::spawn(async move {
                    let drawn = render::render(host, profile, documents, viewer, file, out).await;
                    drop(reply.send(drawn));
                });
            }
            Job::Watch { viewer, reply } => match self.existing() {
                Some(browser) => {
                    tokio::spawn(async move { drop(reply.send(browser.watch(viewer).await)) });
                }
                None => drop(reply.send(Err(text!("The shared browser is closed.")))),
            },
            Job::Downloaded { path } => {
                match files::examine_all(vec![path]).await {
                    Ok(files) => drop(self.files.show(files, &self.stamp).await),
                    Err(problem) => {
                        tracing::debug!(%problem, "the canvas does not show this download");
                    }
                }
                self.publish();
            }
            Job::LastTabClosed { browser } => self.last_tab_closed(&browser),
            Job::Restarted { browser } => self.restarted(&browser),
            Job::FocusBrowser => {
                if self.browser.is_some() {
                    self.open = Some(self.mark(BROWSER_PIPE.to_owned()));
                    self.publish();
                }
            }
            Job::Edited { path } => {
                let key = key_of(&kodosi_os::fs::canonicalize(&path).unwrap_or(path));
                if self.files.contains(&key) {
                    self.change = Some(self.mark(key));
                    self.publish();
                }
            }
            Job::Restore { saved, from } => {
                self.files
                    .restore(saved.paths, saved.preferred, &self.stamp)
                    .await;
                self.screen_back = saved.screen;
                self.bring_back_screen();
                let earlier = browser::own_profile(&self.data_root, from);
                let profile = browser::own_profile(&self.data_root, self.id);
                drop(
                    tokio::task::spawn_blocking(move || {
                        if earlier.is_dir() && !profile.exists() {
                            drop(std::fs::rename(&earlier, &profile));
                        }
                        if let (Some(earlier_cache), Some(profile_cache)) = (
                            shared_browser::profile_cache(&earlier),
                            shared_browser::profile_cache(&profile),
                        ) && earlier_cache
                            .symlink_metadata()
                            .is_ok_and(|metadata| metadata.is_dir())
                            && !profile_cache.exists()
                        {
                            drop(std::fs::rename(&earlier_cache, &profile_cache));
                        }
                    })
                    .await,
                );
                if saved.browser.is_some() {
                    self.browser().reopen_at(saved.browser);
                }
                self.publish();
            }
            Job::End { .. } => {}
        }
    }

    async fn show(&mut self, show: Show, reply: ShowReply) {
        let Show {
            paths,
            address,
            browser_as_it_is,
            screen,
            folder,
            session,
            agent,
        } = show;
        if (address.is_some() || browser_as_it_is)
            && self.browser.is_none()
            && let Some(missing) = browser::missing(&self.agent_browser)
        {
            drop(reply.send(Err(missing)));
            return;
        }
        let screen_line = match self.show_screen(screen, &session).await {
            Ok(line) => line,
            Err(problem) => {
                drop(reply.send(Err(problem)));
                return;
            }
        };
        let can_browse = self.browser.is_some() || browser::missing(&self.agent_browser).is_none();
        let examined = match files::examine_all(paths).await {
            Ok(examined) => examined,
            Err(problem) => {
                drop(reply.send(Err(problem)));
                return;
            }
        };
        let (pages, kept): (Vec<_>, Vec<_>) = examined
            .into_iter()
            .partition(|file| can_browse && file.loads.is_some() && file.address().is_some());
        let showing = self.files.show(kept, &self.stamp).await;
        let mut lines = shown(&showing, &session);
        lines.extend(also_on_canvas(&showing, &self.files));
        let screen = screen_line.is_some();
        lines.extend(screen_line);
        let mut addresses = Vec::from_iter(address);
        for page in pages {
            lines.push(format!(
                "{} loads {} from the network, so it opens in the shared browser.",
                page.name(),
                page.loads.as_deref().unwrap_or_default()
            ));
            addresses.extend(page.address());
        }
        if browser_as_it_is && addresses.is_empty() {
            let at = self
                .browser()
                .page()
                .map_or_default(|address| format!(" at {address}"));
            lines.insert(
                0,
                format!(
                    "The canvas of {session} shows its browser{at}, and it opens for the people who look at this session."
                ),
            );
        }
        let browser = (!addresses.is_empty()).then(|| self.browser());
        let key = if browser.is_some() || browser_as_it_is {
            Some(BROWSER_PIPE.to_owned())
        } else if screen {
            Some(SCREEN_PIPE.to_owned())
        } else {
            showing.shown.first().map(|shown| shown.key.clone())
        };
        if let Some(key) = key {
            self.open = Some(self.mark(key));
        }
        self.publish();
        let files = showing
            .shown
            .into_iter()
            .filter(|file| self.files.contains(&file.key))
            .map(|file| (file.key, file.name))
            .collect();
        let Some(browser) = browser else {
            drop(reply.send(Ok(ShowResult {
                answer: CanvasAnswer::Text {
                    text: lines.join("\n"),
                    code: 0,
                },
                files,
            })));
            return;
        };
        tokio::spawn(async move {
            let opened = open_addresses(&browser, addresses, &folder, &session, agent, lines);
            drop(reply.send(opened.await.map(|answer| ShowResult { answer, files })));
        });
    }

    async fn show_screen(
        &mut self,
        screen: Option<ScreenShown>,
        session: &str,
    ) -> Result<Option<String>, Text> {
        let Some(screen) = screen else {
            return Ok(None);
        };
        let line = shown_screen(&screen, session);
        self.screen.show(screen).await?;
        self.screen_shown = true;
        Ok(Some(line))
    }

    fn bring_back_screen(&mut self) {
        if self.screen_back && *self.available.borrow_and_update() {
            self.screen_back = false;
            self.screen_shown = true;
        }
    }

    async fn request(&mut self, request: CanvasRequest, reply: Reply) {
        match request {
            CanvasRequest::Desktop { .. } => drop(reply.send(Err(busy()))),
            CanvasRequest::Read {
                key,
                revision,
                offset,
            } => {
                let before = self.stamp.now();
                let answer = self.files.read(&key, revision, offset, &self.stamp).await;
                if matches!(&answer, Ok(CanvasAnswer::Stale { revision, .. }) if *revision > before)
                {
                    self.change = Some(self.mark(key));
                    self.publish();
                }
                drop(reply.send(answer));
            }
            CanvasRequest::Remove { keys } => {
                let browser = keys.iter().any(|key| key == BROWSER_PIPE);
                if browser && let Some((browser, _)) = self.browser.take() {
                    tokio::spawn(async move { browser.remove().await });
                }
                let screen = keys.iter().any(|key| key == SCREEN_PIPE);
                if screen {
                    self.screen_shown = false;
                    self.screen_back = false;
                }
                let files = keys
                    .into_iter()
                    .filter(|key| key != BROWSER_PIPE && key != SCREEN_PIPE)
                    .collect::<Vec<_>>();
                if !((browser || screen) && files.is_empty()) {
                    self.files.remove(&files).await;
                }
                self.publish();
                drop(reply.send(Ok(CanvasAnswer::Done)));
            }
            CanvasRequest::ShowScreen => {
                let answer = self.screen.offered().await.map(|()| CanvasAnswer::Done);
                if answer.is_ok() {
                    self.screen_shown = true;
                    self.publish();
                }
                drop(reply.send(answer));
            }
            CanvasRequest::Trash { key } => {
                let answer = self.trash(key).await;
                drop(reply.send(answer));
            }
            CanvasRequest::Act { action } => {
                let browser = self.browser();
                self.publish();
                tokio::spawn(async move { drop(reply.send(browser.act(action).await)) });
            }
        }
    }

    async fn trash(&mut self, key: String) -> Result<CanvasAnswer, Text> {
        let (path, name) = self
            .files
            .file(&key)
            .ok_or_else(|| text!("This item is no longer on the canvas."))?;
        self.documents.close_for_removal(&path).await;
        let moved = tokio::task::spawn_blocking(move || kodosi_os::fs::move_to_trash(&path))
            .await
            .unwrap_or_else(|stopped| Err(std::io::Error::other(stopped)));
        if let Err(problem) = moved {
            tracing::warn!(%problem, "a file of the canvas did not go to the trash");
            return Err(text!(
                "{name} could not be moved to the trash, so it stays in its folder.",
                name = &name
            ));
        }
        self.files.remove(&[key]).await;
        self.publish();
        Ok(CanvasAnswer::Done)
    }

    async fn attach(&mut self, file: SentFile, page: bool) -> Result<String, Text> {
        if !page && super::kind_of(Path::new(&file.name)).is_none() {
            return Err(text!(
                "The canvas shows pages (HTML, Markdown, text), pictures, documents, sheets, presentations and PDFs."
            ));
        }
        let recipient = match (page, &self.browser) {
            (true, Some((browser, _))) => Some(browser),
            (true, None) => return Err(text!("The shared browser is closed.")),
            (false, _) => None,
        };
        let folder = self.folder.borrow().clone();
        let path = attach::place(&folder, &file)
            .await
            .map_err(|_| text!("{name} could not be saved.", name = &file.name))?;
        if let Some(browser) = recipient {
            return browser
                .page_file(path)
                .await
                .ok_or_else(|| text!("The canvas did not take the file."));
        }
        let key = key_of(&path);
        let files = files::examine_all(vec![path]).await?;
        self.files.show(files, &self.stamp).await;
        self.publish();
        Ok(key)
    }

    fn last_tab_closed(&mut self, closed: &Weak<Browser>) {
        let current = self
            .browser
            .as_ref()
            .is_some_and(|(open, _)| Weak::as_ptr(closed) == Arc::as_ptr(open));
        if current && let Some((browser, _)) = self.browser.take() {
            tokio::spawn(async move {
                browser.end().await;
                browser.forget_pages().await;
            });
            self.publish();
        }
    }

    fn restarted(&self, restarted: &Weak<Browser>) {
        if let Some(browser) = self
            .existing()
            .filter(|open| Weak::as_ptr(restarted) == Arc::as_ptr(open))
        {
            tokio::spawn(async move { drop(browser.act(BrowserAct::Wake).await) });
        }
    }

    fn existing(&self) -> Option<Arc<Browser>> {
        self.browser
            .as_ref()
            .map(|(browser, _)| Arc::clone(browser))
    }

    fn mark(&self, key: String) -> CanvasOpen {
        let at = [&self.open, &self.change]
            .into_iter()
            .flatten()
            .map(|mark| mark.at + 1)
            .fold(crate::identity::now_ms(), u64::max);
        CanvasOpen { key, at }
    }

    fn browser(&mut self) -> Arc<Browser> {
        if let Some(browser) = self.existing() {
            return browser;
        }
        let browser = Browser::start(
            Session {
                id: self.id,
                folder: self.folder.clone(),
                shared: self.sharing.clone(),
                show: {
                    let jobs = self.own_jobs.clone();
                    Box::new(move |path| {
                        if let Some(jobs) = jobs.upgrade() {
                            drop(jobs.try_send(Job::Downloaded { path }));
                        }
                    })
                },
                last_tab_closed: {
                    let jobs = self.own_jobs.clone();
                    Box::new(move |browser| {
                        if let Some(jobs) = jobs.upgrade() {
                            drop(jobs.try_send(Job::LastTabClosed { browser }));
                        }
                    })
                },
                restarted: {
                    let jobs = self.own_jobs.clone();
                    Box::new(move |browser| {
                        if let Some(jobs) = jobs.upgrade() {
                            drop(jobs.try_send(Job::Restarted { browser }));
                        }
                    })
                },
                focus: {
                    let jobs = self.own_jobs.clone();
                    Box::new(move || {
                        if let Some(jobs) = jobs.upgrade() {
                            drop(jobs.try_send(Job::FocusBrowser));
                        }
                    })
                },
            },
            Places::of(&self.data_root, self.agent_browser.clone()),
            Arc::clone(&self.browsers),
            self.stamp.clone(),
        );
        let state = browser.state();
        self.browser = Some((Arc::clone(&browser), state));
        browser
    }

    async fn end(&mut self, remove: bool) {
        if remove {
            drop(tokio::fs::remove_dir_all(pictures(&self.data_root, self.id)).await);
        }
        if let Some((browser, _)) = self.browser.take() {
            if remove {
                browser.remove().await;
            } else {
                browser.end().await;
            }
        } else if remove {
            let profile = browser::own_profile(&self.data_root, self.id);
            drop(shared_browser::remove_profile_dir(&profile).await);
        }
    }
}

fn pictures(data_root: &Path, id: Uuid) -> PathBuf {
    data_root.join("render").join(id.to_string())
}

async fn open_addresses(
    browser: &Arc<Browser>,
    addresses: Vec<String>,
    folder: &Path,
    session: &str,
    agent: Option<String>,
    mut lines: Vec<String>,
) -> Result<CanvasAnswer, Text> {
    let mut code = 0;
    for (index, address) in addresses.into_iter().enumerate() {
        let arguments = if index == 0 {
            vec!["open".to_owned(), address]
        } else {
            vec!["tab".to_owned(), "new".to_owned(), address]
        };
        if let CanvasAnswer::Text { text, code: run } = browser
            .run(folder.to_owned(), arguments, session, agent.clone())
            .await?
        {
            lines.push(text.trim_end().to_owned());
            code = code.max(run);
        }
    }
    lines.retain(|line| !line.is_empty());
    Ok(CanvasAnswer::Text {
        text: lines.join("\n"),
        code,
    })
}

fn shown_screen(screen: &ScreenShown, session: &str) -> String {
    match screen {
        ScreenShown::Screen => {
            format!("The canvas of {session} shows this computer's screen to its owner's devices.")
        }
        ScreenShown::Window { words } => format!(
            "The canvas of {session} shows the window on this computer whose app or title holds \u{201c}{words}\u{201d}, or the whole screen when none does, to its owner's devices."
        ),
    }
}

fn shown(showing: &Showing, session: &str) -> Vec<String> {
    let mut lines = Vec::new();
    if !showing.shown.is_empty() {
        let names = showing
            .shown
            .iter()
            .map(|shown| shown.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!(
            "The canvas of {session} shows {names}, and it opens for the people who look at this session."
        ));
    }
    lines.extend(showing.shown.iter().filter_map(|shown| {
        shown.loads.as_ref().map(|address| {
            format!(
                "{} loads {address} from the network, which the canvas does not do. Put what the page needs into the page.",
                shown.name
            )
        })
    }));
    if !showing.dropped.is_empty() {
        lines.push(format!(
            "The canvas keeps {} items, so it no longer shows {}.",
            super::MOST_ITEMS,
            showing.dropped.join(", ")
        ));
    }
    lines
}

fn also_on_canvas(showing: &Showing, files: &Files) -> Option<String> {
    const MOST_LISTED_OTHERS: usize = 6;
    if showing.shown.is_empty() {
        return None;
    }
    let others: Vec<String> = files
        .items()
        .into_iter()
        .filter(|item| !showing.shown.iter().any(|shown| shown.key == item.key))
        .map(|item| {
            if item.missing {
                format!("{} (missing)", item.name)
            } else {
                item.name
            }
        })
        .collect();
    if others.is_empty() {
        return None;
    }
    let listed = if others.len() > MOST_LISTED_OTHERS {
        format!(
            "{}, and {} more",
            others[..MOST_LISTED_OTHERS].join(", "),
            others.len() - MOST_LISTED_OTHERS
        )
    } else {
        others.join(", ")
    };
    Some(format!("Also on the canvas: {listed}."))
}

pub(crate) fn keep_profiles(data_root: &Path, returning: &HashSet<Uuid>) {
    let mut left = browser::left_profiles(data_root, returning);
    left.extend(
        std::fs::read_dir(data_root.join("render"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path()),
    );
    if left.is_empty() {
        return;
    }
    drop(
        std::thread::Builder::new()
            .name("kodosi-profiles".into())
            .spawn(move || {
                for folder in left {
                    drop(std::fs::remove_dir_all(folder));
                }
            }),
    );
}

pub(crate) async fn close_left(data_root: &Path) {
    browser::close_left(data_root).await;
}

fn busy() -> Text {
    tracing::warn!("the queue of a canvas is full, so it refuses a step");
    text!("The canvas is busy. Try again in a moment.")
}
