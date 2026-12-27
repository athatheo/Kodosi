//! How the rest of the runtime reaches a canvas. It hands the canvas's task a step, and does work
//! that takes long itself, with what the task gave out.

use std::{
    fmt::Write as _,
    future::ready,
    path::{Path, PathBuf},
    sync::Arc,
};

use bytes::Bytes;
use documents_cli::Command;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use shared_browser::link::Pages;
use tokio::sync::{mpsc, oneshot, watch};
use uuid::Uuid;

use super::{
    attach,
    browser::Opened,
    browser_agent::{self, AgentBrowser},
    documents::{DocumentAction, DocumentHost, RenderArguments},
    engine::BrowserHost,
    files::{cannot_show, key_of, no_file},
    render,
    show::{Show, ShowResult},
    task::Task,
};
use crate::shared_screen::{ScreenHost, ScreenState};
use crate::{
    canvas::{BrowserAct, Canvas, CanvasAnswer, CanvasRequest},
    desktop::Viewer,
    files::SentFile,
    pipe::{self, PipeEnds},
    pipe::{BROWSER_PIPE, SCREEN_PIPE, SHEET_PIPE},
    text::Text,
};

const STEPS: usize = 64;

/// What the task of a canvas does with its own state.
pub(super) type Step = Box<dyn for<'a> FnOnce(&'a mut Task) -> BoxFuture<'a, ()> + Send>;
pub(super) type Reply<T> = oneshot::Sender<Result<T, Text>>;

fn done() -> BoxFuture<'static, ()> {
    Box::pin(ready(()))
}

#[derive(Clone)]
pub(crate) struct CanvasServices {
    pub(super) data_root: PathBuf,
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
            browsers: Arc::new(BrowserHost::new(data_root, isolated)),
            agent_browser: browser_agent::binary(),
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

/// What a canvas shows again after a restart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedCanvas {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// The file in front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred: Option<usize>,
    /// The pages of its browser, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<Pages>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen: bool,
}

#[derive(Clone)]
pub(crate) struct CanvasHandle {
    pub(super) id: Uuid,
    steps: mpsc::Sender<Step>,
    state: watch::Receiver<Canvas>,
    pub(super) saved: watch::Sender<SavedCanvas>,
    folder: watch::Sender<PathBuf>,
    terminal: bool,
    pub(super) agent: Arc<AgentBrowser>,
    pub(crate) desktop: crate::desktop::Session,
    pub(super) services: CanvasServices,
}

impl CanvasHandle {
    pub(crate) fn spawn(id: Uuid, pages: &Path, services: CanvasServices) -> Self {
        let (steps, waiting) = mpsc::channel(STEPS);
        let (published, state) = watch::channel(Canvas::default());
        let (folder, current) = watch::channel(PathBuf::new());
        let handle = Self {
            id,
            steps,
            state,
            saved: watch::Sender::default(),
            folder,
            terminal: true,
            agent: Arc::new(AgentBrowser::new(
                &services.data_root,
                services.agent_browser.clone(),
                id,
            )),
            desktop: services.desktop.session(),
            services,
        };
        let task = Task::new(&handle, pages, waiting, published, current);
        tokio::spawn(task.run());
        handle
    }

    /// Hands the task a step as soon as it has room. Nobody waits for what comes of it.
    pub(super) async fn step(&self, step: impl FnOnce(&mut Task) + Send + 'static) {
        let step: Step = Box::new(|canvas| {
            step(canvas);
            done()
        });
        drop(self.steps.send(step).await);
    }

    async fn answered<T>(&self, step: impl FnOnce(Reply<T>) -> Step) -> Result<T, Text> {
        let (reply, answer) = oneshot::channel();
        self.steps.try_send(step(reply)).map_err(|_| {
            tracing::warn!("the queue of a canvas is full, so it refuses a step");
            text!("The canvas is busy. Try again in a moment.")
        })?;
        answer
            .await
            .unwrap_or_else(|_| Err(text!("The session of this canvas closed.")))
    }

    pub(super) async fn ask<T: Send + 'static>(
        &self,
        step: impl for<'a> FnOnce(&'a mut Task) -> BoxFuture<'a, Result<T, Text>> + Send + 'static,
    ) -> Result<T, Text> {
        self.answered(|reply| {
            Box::new(|canvas| {
                Box::pin(async move {
                    drop(reply.send(step(canvas).await));
                })
            })
        })
        .await
    }

    /// The window of the browser, as soon as it is open. Who `uses` the browser also starts it, and
    /// opens it again after a problem. `browser` is the one that the window has to belong to.
    pub(super) async fn window(&self, browser: Option<Uuid>, uses: bool) -> Result<Opened, Text> {
        self.answered(|reply| {
            Box::new(move |canvas| {
                canvas.window(browser, uses, reply);
                done()
            })
        })
        .await
    }

    pub(crate) fn set_shared(&self, shared: bool) {
        self.desktop.set_shared(shared);
    }

    pub(crate) fn without_terminal(mut self) -> Self {
        self.terminal = false;
        self
    }

    pub(crate) fn moved_to(&self, folder: PathBuf) {
        self.folder.send_replace(folder.clone());
        // Retire the last agent reveal only on leaving that checkout. A
        // directory change never opens Code or starts a repository worker.
        let Some(at) = self.state.borrow().code.as_ref().map(|code| code.at) else {
            return;
        };
        let job: Step = Box::new(move |task| {
            if task.jobs.len() < STEPS && *task.folder.borrow() == folder {
                task.jobs
                    .start(crate::code::resolve(folder.clone()), move |task, root| {
                        if *task.folder.borrow() == folder
                            && task.code.as_ref().is_some_and(|code| {
                                code.at == at && Some(Path::new(&code.root)) != root.as_deref()
                            })
                        {
                            task.code = None;
                            task.publish();
                        }
                    });
            }
            done()
        });
        drop(self.steps.try_send(job));
    }

    pub(crate) fn state(&self) -> watch::Receiver<Canvas> {
        self.state.clone()
    }

    pub(crate) fn screen_state(&self) -> watch::Receiver<ScreenState> {
        self.services.screen.state()
    }

    pub(crate) fn current(&self) -> Option<Canvas> {
        Some(self.state.borrow().clone()).filter(|canvas| !canvas.is_empty())
    }

    pub(crate) fn saved(&self) -> SavedCanvas {
        self.saved.borrow().clone()
    }

    pub(crate) fn shows(&self, file: &Path) -> bool {
        let saved = self.saved.borrow();
        saved.files.iter().any(|path| Path::new(path) == file)
    }

    pub(crate) async fn show_code(
        &self,
        mut target: crate::canvas::CodeTarget,
    ) -> Result<CanvasAnswer, Text> {
        let folder = self.folder.borrow().clone();
        if !self.terminal
            || crate::code::resolve(folder.clone()).await.as_deref()
                != Some(Path::new(&target.root))
        {
            return Err(Text::plain("The session is in another folder."));
        }
        self.ask(move |task| {
            // The folder may have changed during resolution or in the queue.
            let folder_watch = task.folder.clone();
            let current = folder_watch.borrow();
            if *current != folder {
                return Box::pin(ready(Err(Text::plain("The session is in another folder."))));
            }
            let open = task.mark(crate::pipe::CODE_PIPE.to_owned());
            target.at = open.at;
            task.code = Some(target);
            task.open = Some(open);
            task.publish();
            Box::pin(ready(Ok(CanvasAnswer::Text {
                text: "Sent a Code request. Only desktops with Code enabled can open it. Viewing is not confirmed.".to_owned(),
                code: 0,
            })))
        })
        .await
    }

    pub(crate) async fn show(&self, show: Show) -> Result<ShowResult, Text> {
        let (folder, session) = (show.folder.clone(), show.session.clone());
        let agent = show.agent.clone();
        let mut shown = self.ask(move |canvas| Box::pin(canvas.show(show))).await?;
        let mut code = 0;
        for (index, address) in shown.addresses.into_iter().enumerate() {
            let arguments: &[_] = if index == 0 {
                &["open".to_owned(), address]
            } else {
                &["tab".to_owned(), "new".to_owned(), address]
            };
            let opened = self.drive(false, folder.clone(), arguments, &session, agent.clone());
            if let CanvasAnswer::Text { text, code: run } = opened.await? {
                shown.lines.push(text.trim_end().to_owned());
                code = code.max(run);
            }
        }
        shown.lines.retain(|line| !line.is_empty());
        Ok(ShowResult {
            answer: CanvasAnswer::Text {
                text: shown.lines.join("\n"),
                code,
            },
            files: shown.files,
        })
    }

    pub(crate) async fn take_off(&self, file: &Path) -> Result<CanvasAnswer, Text> {
        let keys = vec![key_of(file)];
        self.request(CanvasRequest::Remove { keys }).await
    }

    /// `owner` says where the owner of this computer asks from. Anyone else has none.
    pub(crate) async fn document(
        &self,
        key: &str,
        view: String,
        person: String,
        name: String,
        owner: Option<Viewer>,
    ) -> Result<PipeEnds, Text> {
        if let Some(thing) = key.strip_prefix(SHEET_PIPE) {
            return self.sheet(thing.to_owned(), person, name).await;
        }
        let local = matches!(owner, Some(Viewer::Local));
        let viewer = |local| shared_browser::Viewer {
            id: view,
            person: person.clone(),
            name: name.clone(),
            local,
        };
        match key {
            crate::pipe::CODE_PIPE => {
                if !self.terminal {
                    return Err(Text::plain("Code needs a terminal session."));
                }
                crate::code::open(
                    self.folder.subscribe(),
                    self.services.data_root.join("code-tools"),
                )
                .await
            }
            crate::pipe::WINDOW_PIPE => {
                let owner = owner.ok_or_else(not_the_owner)?;
                self.desktop.watch(owner, person, name).await
            }
            SCREEN_PIPE if local => Err(not_the_owner()),
            SCREEN_PIPE => {
                owner.ok_or_else(not_the_owner)?;
                if self.state.borrow().screen.is_none() {
                    return Err(text!("This computer's screen is not on the canvas."));
                }
                self.services.screen.watch(viewer(false)).await
            }
            BROWSER_PIPE => {
                let window = self.window(None, false).await?.window;
                let watching = window.watch(viewer(local)).await;
                watching
                    .map(pipe::carry)
                    .map_err(|problem| Text::plain(problem.to_string()))
            }
            file => {
                let shown = |canvas: &Canvas| {
                    let mut items = canvas.items.iter();
                    items.any(|item| item.key == file && item.view.is_some())
                };
                if !shown(&self.state.borrow()) {
                    return Err(text!("This file is not on the canvas."));
                }
                let viewer = documents::Viewer {
                    id: person,
                    name,
                    can_edit: true,
                };
                self.services.documents.open(Path::new(file), viewer).await
            }
        }
    }

    async fn sheet(&self, thing: String, person: String, name: String) -> Result<PipeEnds, Text> {
        if !self.state.borrow().holds(&thing) {
            return Err(text!("This item is no longer on the canvas."));
        }
        let canvas = self.clone();
        self.ask(move |task| Box::pin(ready(Ok(task.sit_down(canvas, thing, person, name)))))
            .await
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
        let command = match DocumentAction::parse(arguments) {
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
        let (mut created, mut edited) = (None, None);
        match &command {
            Command::New(new) => created = Some((new.file.clone(), new.from.clone())),
            Command::Apply(apply) => edited = Some(apply.file.clone()),
            _ => {}
        }
        let mut answer = self.services.documents.run(&viewer, command).await;
        if let CanvasAnswer::Text { text, code: 0 } = &mut answer {
            if let Some((file, from)) = created {
                self.say_how_to_show(text, &folder, &file, from);
            }
            if let Some(file) = edited {
                self.step(move |canvas| canvas.edited(file)).await;
            }
        }
        answer
    }

    fn say_how_to_show(
        &self,
        text: &mut String,
        folder: &Path,
        file: &Path,
        from: Option<PathBuf>,
    ) {
        let shown = file.strip_prefix(folder).unwrap_or(file).display();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let _ = write!(text, "Run `kodosi show {shown}` to open it on the canvas.");
        let source = from.map(|from| key_of(&kodosi_os::fs::canonicalize(&from).unwrap_or(from)));
        let canvas = self.state.borrow();
        if let Some(item) = canvas
            .items
            .iter()
            .find(|item| Some(&item.key) == source.as_ref())
        {
            let _ = write!(text, " ({} is still on the canvas.)", item.name);
        }
        text.push('\n');
    }

    async fn render(
        &self,
        viewer: documents::Viewer,
        folder: &Path,
        parsed: RenderArguments,
    ) -> CanvasAnswer {
        let file = folder.join(parsed.file);
        let own = pictures(&self.services.data_root, self.id);
        let out = parsed.out.map_or(own, |out| folder.join(out));
        let viewer = documents::Viewer {
            can_edit: false,
            ..viewer
        };
        let shared = *self.desktop.sharing().borrow();
        let drawn = async {
            // The browser of a shared session has the profile that this drawing uses too.
            if shared
                && let Some(leaving) = self
                    .ask(|canvas| Box::pin(ready(Ok(canvas.leaving.clone()))))
                    .await?
            {
                leaving.cancelled().await;
            }
            let profile = shared.then(|| self.id.to_string());
            let CanvasServices {
                browsers,
                documents,
                ..
            } = &self.services;
            render::render(browsers, profile, documents, viewer, &file, &out).await
        };
        drawn.await.unwrap_or_else(|problem| CanvasAnswer::Text {
            text: format!("{problem}\n"),
            code: 1,
        })
    }

    pub(crate) async fn request(&self, request: CanvasRequest) -> Result<CanvasAnswer, Text> {
        self.request_from(Some(Viewer::Local), request).await
    }

    pub(crate) async fn request_from(
        &self,
        owner: Option<Viewer>,
        request: CanvasRequest,
    ) -> Result<CanvasAnswer, Text> {
        match (request, owner) {
            (CanvasRequest::Desktop { .. } | CanvasRequest::ShowScreen, None) => {
                Err(not_the_owner())
            }
            (CanvasRequest::Desktop { intent }, Some(owner)) => {
                let state = self.desktop.owner(owner, intent).await;
                Ok(CanvasAnswer::Desktop { state })
            }
            (CanvasRequest::ShowScreen, _) => {
                self.services.screen.offered().await?;
                self.ask(|canvas| Box::pin(ready(Ok(canvas.show_offered_screen()))))
                    .await
            }
            (
                CanvasRequest::Act {
                    action: BrowserAct::Wake,
                },
                _,
            ) => self.window(None, true).await.map(|_| CanvasAnswer::Done),
            (
                CanvasRequest::Read {
                    key,
                    revision,
                    offset,
                    ..
                },
                _,
            ) if key == BROWSER_PIPE => {
                let picture = if offset == 0 {
                    Some(self.browser_picture().await?)
                } else {
                    None
                };
                self.ask(move |canvas| {
                    Box::pin(ready(canvas.files.read_browser(revision, offset, picture)))
                })
                .await
            }
            (
                CanvasRequest::Read {
                    key,
                    preview,
                    revision,
                    offset,
                },
                _,
            ) => {
                self.ask(move |canvas| Box::pin(canvas.read(key, revision, offset, preview)))
                    .await
            }
            (CanvasRequest::Show { link }, _) => {
                let file = crate::links::file_here(&link).ok_or_else(|| no_file(&link))?;
                let key = self.ask(|canvas| Box::pin(canvas.put(file))).await?;
                Ok(CanvasAnswer::Shown { key })
            }
            (CanvasRequest::Remove { keys }, _) => {
                self.ask(|canvas| Box::pin(canvas.remove(keys))).await
            }
            (CanvasRequest::Trash { key }, _) => {
                self.ask(|canvas| Box::pin(canvas.trash(key))).await
            }
            (
                CanvasRequest::Erase {
                    key,
                    sheet,
                    strokes,
                },
                _,
            ) => {
                self.step(move |canvas| canvas.erase(&key, &sheet, strokes))
                    .await;
                Ok(CanvasAnswer::Done)
            }
        }
    }

    async fn browser_picture(&self) -> Result<Bytes, Text> {
        let window = self.ask(|canvas| Box::pin(ready(canvas.shown_window())));
        let picture = window.await?.picture().await.map_err(|problem| {
            tracing::warn!(%problem, "the browser gave no picture of its page");
            text!("The browser is busy. Try again.")
        })?;
        Ok(picture.into())
    }

    pub(crate) async fn attach(&self, file: SentFile, page: bool) -> Result<String, Text> {
        let shows = || {
            crate::canvas::kind_of(Path::new(&file.name)).is_some()
                || crate::files::is_text(&file.bytes)
        };
        if !page && !shows() {
            return Err(cannot_show(&file.name));
        }
        let window = if page {
            Some(
                self.ask(|canvas| Box::pin(ready(canvas.shown_window())))
                    .await?,
            )
        } else {
            None
        };
        let folder = self.folder.borrow().clone();
        let path = attach::place(&folder, &file)
            .await
            .map_err(|_| text!("{name} could not be saved.", name = &file.name))?;
        if let Some(window) = window {
            return window
                .page_file(path)
                .await
                .ok_or_else(|| text!("The canvas did not take the file."));
        }
        self.ask(|canvas| Box::pin(canvas.put(path))).await
    }

    pub(crate) fn restore(&self, saved: SavedCanvas, from: Uuid) {
        self.saved.send_replace(saved.clone());
        let restore: Step = Box::new(move |canvas| Box::pin(canvas.restore(saved, from)));
        drop(self.steps.try_send(restore));
    }

    /// Ends the canvas. `remove` also removes what it keeps for this session.
    pub(crate) fn end(&self, remove: bool) -> impl Future<Output = ()> + use<> {
        self.desktop.close();
        let steps = self.steps.clone();
        async move {
            let (ended, end) = oneshot::channel();
            let step: Step = Box::new(move |canvas| {
                canvas.ends = Some((remove, ended));
                done()
            });
            if steps.send(step).await.is_ok() {
                drop(end.await);
            }
        }
    }
}

pub(super) fn pictures(data_root: &Path, id: Uuid) -> PathBuf {
    data_root.join("render").join(id.to_string())
}

fn not_the_owner() -> Text {
    text!("Only the other devices of this computer's owner watch its screen.")
}

#[cfg(test)]
mod code_tests {
    use crate::{
        canvas::{
            CodeTarget,
            view::{Action, Held, View, step},
        },
        pipe::CODE_PIPE,
    };

    #[tokio::test]
    async fn a_code_reveal_follows_only_on_enabled_views_of_the_same_checkout() {
        let home = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let canvas = super::super::tests::canvas(home.path());
        let root = crate::code::root(home.path()).unwrap();
        canvas.moved_to(root.clone());
        let target: CodeTarget = serde_json::from_value(serde_json::json!({
            "root":root,"kind":"file","path":"src/main.rs","from":4,"to":7
        }))
        .unwrap();
        canvas.show_code(target.clone()).await.unwrap();
        let state = canvas.current().unwrap();
        assert!(state.items.is_empty());
        let at = state.code.unwrap().at;
        for enabled in [false, true] {
            let held = Held {
                open: state.open.clone(),
                code: enabled.then_some(at),
                ..Held::default()
            };
            let observed = step(
                View::default(),
                Action::Observe {
                    canvas: Some(held),
                    started: Some(0),
                    connected: true,
                },
            );
            let followed = step(
                observed.view,
                Action::Follow {
                    open: false,
                    opens: true,
                },
            );
            assert_eq!(followed.revealed, enabled);
            assert_eq!(
                followed.drawn.current.as_deref(),
                enabled.then_some(CODE_PIPE)
            );
        }
        let mut published = canvas.state();
        canvas.moved_to(other.path().to_owned());
        assert!(canvas.show_code(target).await.is_err());
        let cleared = published
            .wait_for(|state| state.code.is_none())
            .await
            .unwrap();
        assert!(cleared.open.is_none());
    }

    #[tokio::test]
    async fn a_canvas_without_a_terminal_cannot_open_a_repository_pipe() {
        let home = tempfile::tempdir().unwrap();
        let canvas = super::super::tests::canvas(home.path()).without_terminal();
        canvas.moved_to(home.path().to_owned());
        let result = canvas
            .document(
                CODE_PIPE,
                String::new(),
                String::new(),
                String::new(),
                Some(crate::desktop::Viewer::Local),
            )
            .await;
        assert!(result.is_err());
    }
}
