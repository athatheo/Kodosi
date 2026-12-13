use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use serde_json::Value;
use shared_browser::{Driver, Place, State, Viewer, Window};
use tokio::{sync::watch, time::Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    BrowserAct, BrowserAction, BrowserDoing, BrowserDoingKind, BrowserHighlight, BrowserPoint,
    BrowserState, BrowserTab, CanvasAnswer, CanvasBrowser, PipeEnds,
    engine::BrowserHost,
    files::Stamp,
    pipe::{self, Viewed},
};
use crate::text::Text;

const COMMAND_LIMIT: Duration = Duration::from_mins(2);
const QUICK_LIMIT: Duration = Duration::from_secs(30);
const HIGHLIGHT_WATCHED_LIMIT: Duration = Duration::from_secs(30);
const HIGHLIGHT_MAX_LIMIT: Duration = Duration::from_secs(60);
const SETTLE_WAIT: Duration = Duration::from_millis(50);
const SETTLE_TRIES: usize = 15;
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(150);
const POINTER_LEAD: Duration = Duration::from_millis(280);
const INSTANT_SCROLL_JS: &str = "(()=>{const k=Symbol.for('kodosi.instantScroll');let w=window;try{for(;;){const d=w.document;if(!d[k]){const s=new CSSStyleSheet();s.replaceSync('*,*::before,*::after{scroll-behavior:auto!important}');d.adoptedStyleSheets=[...d.adoptedStyleSheets,s];d[k]=s}if(w===w.top)break;w=w.parent}}catch{}})()";
const OWN_SCROLL_JS: &str = "(()=>{const k=Symbol.for('kodosi.instantScroll');let w=window;try{for(;;){const d=w.document,s=d[k];if(s){d.adoptedStyleSheets=d.adoptedStyleSheets.filter(x=>x!==s);delete d[k]}if(w===w.top)break;w=w.parent}}catch{}})()";
const FRAME_OFFSET_JS: &str = "(()=>{let x=0,y=0,w=window;try{while(w&&w!==w.top){const f=w.frameElement;if(!f)return{x:0,y:0,crossOrigin:true};const r=f.getBoundingClientRect(),s=w.parent.getComputedStyle(f);x+=r.left+(parseFloat(s.borderLeftWidth)||0)+(parseFloat(s.paddingLeft)||0);y+=r.top+(parseFloat(s.borderTopWidth)||0)+(parseFloat(s.paddingTop)||0);w=w.parent}return{x,y,crossOrigin:false,page:w.location.href}}catch{return{x:0,y:0,crossOrigin:true}}})()";
pub(super) const MOST_OUTPUT: usize = 1024 * 1024;
const MOST_READ: usize = MOST_OUTPUT + 3;
const FIRST_SIZE: (u32, u32) = (1280, 720);
const MOST_KEPT_ADDRESS: usize = 4096;
const DAEMON_IDLE_MS: &str = "60000";
const FIRST_PAGE: &str = "about:blank";
/// Renaming this orphans existing browser profiles and their sign-ins.
pub(super) const KEPT_PROFILE: &str = "person";
const NOT_HERE_FLAGS: &[&str] = &[
    "--cdp",
    "--cdp-headers",
    "--session",
    "--session-name",
    "--restore",
    "--restore-save",
    "--restore-check-url",
    "--restore-check-text",
    "--restore-check-fn",
    "--profile",
    "--executable-path",
    "--engine",
    "--config",
    "--auto-connect",
    "--namespace",
    "--provider",
    "-p",
    "--headed",
    "--debug",
    "--idle-timeout",
    "--action-policy",
    "--confirm-actions",
    "--confirm-interactive",
    "--no-auto-dialog",
];
const NOT_HERE_COMMANDS: &[&str] = &[
    "connect",
    "install",
    "upgrade",
    "stream",
    "dashboard",
    "mcp",
    "plugin",
    "doctor",
];
const GLOBAL_VALUE_FLAGS: &[&str] = &[
    "--headers",
    "--timeout",
    "--user-agent",
    "--proxy",
    "--proxy-bypass",
    "--args",
    "--color-scheme",
    "--max-output",
    "--allowed-domains",
    "--download-path",
    "--state",
    "--viewport",
    "--device",
    "--geolocation",
    "--timezone",
    "--locale",
    "--media",
    "--extension",
    "--channel",
    "--storage-state",
    "--auth-vault",
    "--encryption-key",
    "--init-script",
    "--enable",
    "--capture",
    "--input-mode",
    "--screenshot-dir",
    "--screenshot-quality",
    "--screenshot-format",
    "--ca-cert",
    "--model",
];
const ACTION_VALUE_FLAGS: &[&str] = &[
    "--selector",
    "-s",
    "--depth",
    "-d",
    "--output",
    "-o",
    "--wait",
    "--domain",
    "--origin",
    "--name",
    "--button",
    "--modifiers",
];
const MISSING_WORD: &str = "Missing arguments for:";
const POWERSHELL_WORDS: &str = "PowerShell drops a word that starts with @ or #. Write a reference without the @ sign, for example e2, and a selector such as \"#name\" in quotes.";

pub(super) struct Places {
    binary: PathBuf,
    sockets: PathBuf,
    config: PathBuf,
}

impl Places {
    pub(super) fn of(data_root: &Path, binary: PathBuf) -> Self {
        Self {
            binary,
            sockets: sockets(data_root),
            config: data_root.join("browser").join("agent-browser.json"),
        }
    }
}

pub(super) fn agent_browser() -> PathBuf {
    let name = if cfg!(windows) {
        "agent-browser.exe"
    } else {
        "agent-browser"
    };
    std::env::current_exe()
        .ok()
        .map(|program| kodosi_os::fs::canonicalize(&program).unwrap_or(program))
        .and_then(|program| program.parent().map(|folder| folder.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

pub(super) fn sockets(data_root: &Path) -> PathBuf {
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&crate::local_host::namespace(data_root)) {
        return folder.join("browser");
    }
    data_root.join("browser").join("sockets")
}

pub(super) fn own_profile(data_root: &Path, id: Uuid) -> PathBuf {
    data_root
        .join("browser")
        .join("profiles")
        .join(id.to_string())
}

pub(super) fn missing(agent_browser: &Path) -> Option<Text> {
    (!agent_browser.is_file()).then(no_agent_browser)
}

fn no_agent_browser() -> Text {
    text!("This Kodosi has no agent-browser for the shared browser.")
}

#[derive(Clone)]
struct Highlighted {
    at: u64,
    folder: PathBuf,
    target: String,
    page: Option<String>,
}

#[derive(Default)]
struct Activity {
    command_at: Option<Instant>,
    introduced: bool,
    address: Option<String>,
    shown_downloads: HashSet<String>,
    highlighted: Option<Highlighted>,
}

pub(super) struct Run {
    pub(super) code: i32,
    pub(super) output: String,
}

pub(super) struct Session {
    pub(super) id: Uuid,
    pub(super) folder: watch::Receiver<PathBuf>,
    pub(super) shared: watch::Receiver<bool>,
    pub(super) show: Box<dyn Fn(PathBuf) + Send + Sync>,
    pub(super) last_tab_closed: Box<dyn Fn(Weak<Browser>) + Send + Sync>,
    pub(super) restarted: Box<dyn Fn(Weak<Browser>) + Send + Sync>,
    pub(super) focus: Box<dyn Fn() + Send + Sync>,
}

pub(super) struct Browser {
    session: Session,
    places: Places,
    host: Arc<BrowserHost>,
    stamp: Stamp,
    state: watch::Sender<CanvasBrowser>,
    commands: tokio::sync::Mutex<()>,
    window: tokio::sync::Mutex<Option<Window>>,
    activity: Mutex<Activity>,
    closed: CancellationToken,
}

impl Browser {
    pub(super) fn start(
        session: Session,
        places: Places,
        host: Arc<BrowserHost>,
        stamp: Stamp,
    ) -> Arc<Self> {
        let (width, height) = FIRST_SIZE;
        let own_sign_ins = *session.shared.borrow();
        Arc::new(Self {
            session,
            places,
            host,
            state: watch::Sender::new(CanvasBrowser {
                state: BrowserState::Asleep,
                changed: stamp.next(),
                tabs: Vec::new(),
                width,
                height,
                getting: None,
                doing: None,
                highlight: None,
                last: None,
                problem: None,
                own_sign_ins,
            }),
            stamp,
            commands: tokio::sync::Mutex::new(()),
            window: tokio::sync::Mutex::new(None),
            activity: Mutex::new(Activity::default()),
            closed: CancellationToken::new(),
        })
    }

    pub(super) fn state(&self) -> watch::Receiver<CanvasBrowser> {
        self.state.subscribe()
    }

    fn change(&self, change: impl FnOnce(&mut CanvasBrowser)) {
        self.state.send_modify(change);
    }

    pub(super) fn reopen_at(&self, address: Option<String>) {
        self.activity(|activity| activity.address = address);
    }

    pub(super) fn page(&self) -> Option<String> {
        self.activity(|activity| activity.address.clone())
    }

    pub(super) async fn page_file(&self, path: PathBuf) -> Option<String> {
        let window = self.window.lock().await.clone()?;
        window.page_file(path).await
    }

    fn activity<T>(&self, use_it: impl FnOnce(&mut Activity) -> T) -> T {
        use_it(
            &mut self
                .activity
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    async fn window(self: &Arc<Self>) -> Result<Window, Text> {
        let open = self
            .window
            .lock()
            .await
            .as_ref()
            .filter(|window| window.is_open())
            .cloned();
        if let Some(window) = open {
            return Ok(window);
        }
        self.change(|state| {
            state.state = BrowserState::Starting;
            state.problem = None;
        });
        let browsers = self
            .host
            .browsers(|part| self.change(|state| state.getting = Some(part)))
            .await
            .map_err(|problem| self.problem(problem))?;
        self.change(|state| state.getting = None);
        let mut open = self.window.lock().await;
        if let Some(window) = open.as_ref().filter(|window| window.is_open()) {
            return Ok(window.clone());
        }
        if self.closed.is_cancelled() {
            return Err(text!("The session of this canvas closed."));
        }
        let shared = *self.session.shared.borrow();
        let profile = if shared {
            self.session.id.to_string()
        } else {
            KEPT_PROFILE.to_owned()
        };
        let place = Place {
            profile,
            window: self.session.id.to_string(),
            address: self
                .activity(|activity| activity.address.clone())
                .unwrap_or_else(|| FIRST_PAGE.to_owned()),
            folder: self.session.folder.borrow().clone(),
            shared,
        };
        let window = browsers
            .open(place)
            .await
            .map_err(|problem| self.problem(Text::plain(problem.to_string())))?;
        tokio::spawn(follow(
            Arc::downgrade(self),
            window.clone(),
            self.closed.clone(),
        ));
        *open = Some(window.clone());
        drop(open);
        Ok(window)
    }

    fn show(&self, window: &State) -> bool {
        let tabs: Vec<BrowserTab> = window
            .tabs
            .iter()
            .take(super::MOST_TABS)
            .map(|tab| BrowserTab {
                id: cut(&tab.id, 64),
                title: cut(&tab.title, super::MOST_TITLE),
                url: cut(&tab.address, super::MOST_URL),
                active: tab.active,
            })
            .collect();
        if let Some(address) = kept_address(&window.tabs) {
            self.activity(|activity| activity.address = Some(address.to_owned()));
        }
        for download in window.downloads.iter().filter(|download| download.done) {
            let new =
                self.activity(|activity| activity.shown_downloads.insert(download.path.clone()));
            if new {
                (self.session.show)(PathBuf::from(&download.path));
            }
        }
        let page = page_url(&tabs);
        let highlighted_here = self.activity(|activity| {
            activity
                .highlighted
                .as_ref()
                .and_then(|shown| shown.page.as_deref())
                .is_some_and(|measured| Some(measured) == page)
        });
        let mut left_page = false;
        let mut remeasure = false;
        self.change(|state| {
            left_page = page_url(&state.tabs) != page_url(&tabs) && !highlighted_here;
            let size_changed = state.width != window.width || state.height != window.height;
            if !left_page && size_changed && state.highlight.is_some() {
                remeasure = true;
            }
            state.state = BrowserState::Awake;
            state.tabs = tabs;
            state.width = window.width;
            state.height = window.height;
            state.problem = None;
        });
        if left_page {
            self.clear_highlight();
        }
        remeasure
    }

    fn set_highlight(&self, next: Option<(BrowserHighlight, Highlighted)>) {
        if let Some((highlight, tracked)) = next {
            self.activity(|activity| activity.highlighted = Some(tracked));
            self.change(|state| state.highlight = Some(highlight));
        } else {
            let had = self.activity(|activity| activity.highlighted.take().is_some());
            if had || self.state.borrow().highlight.is_some() {
                self.state
                    .send_if_modified(|state| state.highlight.take().is_some());
            }
        }
    }

    fn clear_highlight(&self) {
        self.set_highlight(None);
    }

    fn clear_highlight_if(&self, at: u64) {
        let cleared = self.activity(|activity| {
            let same = activity
                .highlighted
                .as_ref()
                .is_some_and(|item| item.at == at);
            if same {
                activity.highlighted = None;
            }
            same
        });
        if cleared {
            self.state.send_if_modified(|state| {
                let same = state.highlight.as_ref().is_some_and(|shown| shown.at == at);
                if same {
                    state.highlight = None;
                }
                same
            });
        }
    }

    async fn point(&self, folder: &Path, driver: &Driver, target: &str) -> Option<BrowserPoint> {
        let run = self
            .agent_browser(
                folder,
                &[
                    "get".into(),
                    "box".into(),
                    target.to_owned(),
                    "--json".into(),
                ],
                driver,
                QUICK_LIMIT,
            )
            .await
            .ok()
            .filter(|run| run.code == 0)?;
        let (width, height) = {
            let state = self.state.borrow();
            (state.width, state.height)
        };
        middle(&run.output, width, height)
    }

    pub(super) async fn run(
        self: &Arc<Self>,
        folder: PathBuf,
        arguments: Vec<String>,
        session: &str,
        agent: Option<String>,
    ) -> Result<CanvasAnswer, Text> {
        if let Some(refused) = refused(&arguments) {
            return Err(refused_error(refused));
        }
        let _one = self.commands.lock().await;
        let window = self.window().await?;
        let command = BrowserCommand::parse(&arguments);
        let acting = command.acting();
        window.driven(acting).await;
        let driver = window.driver().clone();
        let used = self.activity(|activity| {
            let used = window
                .used_at()
                .map(Instant::from_std)
                .filter(|used| activity.command_at.is_none_or(|command| *used > command))
                .map(|used| used.elapsed().as_secs());
            activity.command_at = Some(Instant::now());
            used
        });
        let agent = agent.unwrap_or_else(|| "The agent".to_owned());
        if command.name == "highlight" {
            return self
                .run_highlight(&folder, &window, &arguments, session, agent, used)
                .await;
        }
        if acting {
            self.clear_highlight();
        }
        if let Some((kind, target)) = command.doing {
            let point = match target.filter(|_| window.is_watched()) {
                Some(target) => self.point(&folder, &driver, target).await,
                None => None,
            };
            let doer = agent.clone();
            self.change(|state| {
                state.doing = Some(BrowserDoing {
                    agent: doer,
                    kind,
                    point,
                });
            });
            if point.is_some() {
                tokio::time::sleep(POINTER_LEAD).await;
            }
        }
        let run = self
            .agent_browser(&folder, &arguments, &driver, COMMAND_LIMIT)
            .await;
        let action = acting.then(|| BrowserAction {
            agent,
            words: command.words(),
        });
        self.finish(action);
        let run = run.map_err(|problem| self.problem(problem))?;
        Ok(self.format_answer(run.output, run.code, session, used))
    }

    async fn run_highlight(
        self: &Arc<Self>,
        folder: &Path,
        window: &Window,
        arguments: &[String],
        session: &str,
        agent: String,
        used: Option<u64>,
    ) -> Result<CanvasAnswer, Text> {
        let json = arguments.iter().any(|word| word == "--json");
        let command = BrowserCommand::parse(arguments);
        let Some(target) = command.operand else {
            return Ok(self.highlight_reply(
                "Missing element to highlight.".to_owned(),
                1,
                json,
                session,
                used,
            ));
        };
        let ((x, y, width, height), page) = match self
            .measure_highlight(folder, window, target)
            .await
            .map_err(|problem| self.problem(problem))?
        {
            Measured::Box(area, page) => (area, page),
            Measured::Refused(message) => {
                return Ok(self.highlight_reply(message, 1, json, session, used));
            }
        };
        let at = self.stamp.next();
        let highlight = BrowserHighlight {
            agent: cut(&agent, 64),
            x,
            y,
            width,
            height,
            at,
        };
        let action = BrowserAction {
            agent,
            words: command.words(),
        };
        self.set_highlight(Some((
            highlight,
            Highlighted {
                at,
                folder: folder.to_path_buf(),
                target: target.to_owned(),
                page,
            },
        )));
        self.change(|state| {
            state.doing = None;
            state.last = Some(action);
            state.changed = at;
        });
        (self.session.focus)();
        self.clear_highlight_later(at, window.watched());
        if json {
            return Ok(CanvasAnswer::Text {
                text: serde_json::json!({
                    "success": true,
                    "data": { "target": target, "x": x, "y": y, "width": width, "height": height }
                })
                .to_string(),
                code: 0,
            });
        }
        Ok(self.format_answer(
            format!("Highlighted {target} on the browser of {session}."),
            0,
            session,
            used,
        ))
    }

    fn highlight_reply(
        &self,
        message: String,
        code: i32,
        json: bool,
        session: &str,
        used: Option<u64>,
    ) -> CanvasAnswer {
        if json {
            return CanvasAnswer::Text {
                text: serde_json::json!({ "success": false, "error": message }).to_string(),
                code,
            };
        }
        self.format_answer(message, code, session, used)
    }

    async fn measure_highlight(
        &self,
        folder: &Path,
        window: &Window,
        target: &str,
    ) -> Result<Measured, Text> {
        let driver = window.driver();
        // CSS `scroll-behavior: smooth` leaves the element on its way while it is measured, and
        // Chromium throttles that scroll when nobody watches.
        drop(
            self.agent_browser(
                folder,
                &["eval".into(), INSTANT_SCROLL_JS.into()],
                driver,
                QUICK_LIMIT,
            )
            .await,
        );
        let boxed = self.settled_box(folder, driver, target).await;
        let offset = self.own_scroll_and_frame_offset(folder, driver).await;
        let boxed = boxed?;
        if boxed.code != 0 {
            return Ok(Measured::Refused(boxed.output));
        }
        let (dx, dy, page) = match offset {
            FrameOffset::Offset { dx, dy, page } => (dx, dy, page),
            FrameOffset::CrossOrigin => {
                return Ok(Measured::Refused(format!(
                    "Cannot measure {target} inside a cross-origin iframe. Run `kodosi browser frame main` and highlight the iframe element instead."
                )));
            }
        };
        let (viewport_width, viewport_height) = {
            let state = window.state();
            let current = state.borrow();
            (current.width, current.height)
        };
        Ok(
            bounds(&boxed.output, dx, dy, viewport_width, viewport_height).map_or_else(
                || Measured::Refused(format!("Could not find a visible area for {target}.")),
                |area| Measured::Box(area, page),
            ),
        )
    }

    async fn settled_box(&self, folder: &Path, driver: &Driver, target: &str) -> Result<Run, Text> {
        let scrolled = self
            .agent_browser(
                folder,
                &["scrollintoview".into(), target.to_owned()],
                driver,
                QUICK_LIMIT,
            )
            .await?;
        if scrolled.code != 0 {
            return Ok(scrolled);
        }
        let box_args = [
            "get".to_owned(),
            "box".to_owned(),
            target.to_owned(),
            "--json".to_owned(),
        ];
        let mut previous: Option<RawBox> = None;
        let mut tries = 0;
        loop {
            let boxed = self
                .agent_browser(folder, &box_args, driver, QUICK_LIMIT)
                .await?;
            tries += 1;
            let raw = raw_box(&boxed.output).filter(|_| boxed.code == 0);
            let settled = match (previous, raw) {
                (Some(before), Some(now)) => raw_settled(before, now),
                (_, None) => true,
                (None, Some(_)) => false,
            };
            if settled || tries == SETTLE_TRIES {
                return Ok(boxed);
            }
            previous = raw;
            tokio::time::sleep(SETTLE_WAIT).await;
        }
    }

    async fn own_scroll_and_frame_offset(&self, folder: &Path, driver: &Driver) -> FrameOffset {
        let Ok(run) = self
            .agent_browser(
                folder,
                &[
                    "eval".into(),
                    "--json".into(),
                    format!("({OWN_SCROLL_JS},{FRAME_OFFSET_JS})"),
                ],
                driver,
                QUICK_LIMIT,
            )
            .await
        else {
            return FrameOffset::UNKNOWN;
        };
        if run.code != 0 {
            return FrameOffset::UNKNOWN;
        }
        parse_frame_offset(&run.output)
    }

    async fn remeasure_highlight(&self, window: &Window) {
        let _one = self.commands.lock().await;
        let Some(active) = self.activity(|activity| activity.highlighted.clone()) else {
            return;
        };
        if !window.is_open() {
            return;
        }
        match self
            .measure_highlight(&active.folder, window, &active.target)
            .await
        {
            Ok(Measured::Box((x, y, width, height), _)) => {
                self.change(|state| {
                    if let Some(shown) = state
                        .highlight
                        .as_mut()
                        .filter(|shown| shown.at == active.at)
                    {
                        shown.x = x;
                        shown.y = y;
                        shown.width = width;
                        shown.height = height;
                    }
                });
            }
            Ok(Measured::Refused(_)) | Err(_) => self.clear_highlight_if(active.at),
        }
    }

    fn clear_highlight_later(self: &Arc<Self>, at: u64, mut watched: watch::Receiver<bool>) {
        let weak = Arc::downgrade(self);
        let closed = self.closed.clone();
        tokio::spawn(async move {
            if highlight_wait(&closed, &mut watched).await
                && let Some(browser) = weak.upgrade()
            {
                browser.clear_highlight_if(at);
            }
        });
    }

    fn format_answer(
        &self,
        mut text: String,
        code: i32,
        session: &str,
        used: Option<u64>,
    ) -> CanvasAnswer {
        if cfg!(windows) && text.starts_with(MISSING_WORD) {
            push_line(&mut text, POWERSHELL_WORDS);
        }
        let introduces = code == 0
            && self.activity(|activity| !std::mem::replace(&mut activity.introduced, true));
        if introduces {
            push_line(
                &mut text,
                &format!(
                    "The browser is on the canvas of {session}. The people in this session see it there and can use it too."
                ),
            );
        }
        if let Some(seconds) = used {
            push_line(
                &mut text,
                &format!(
                    "A person used the browser {seconds} s ago. Take a new snapshot before you use refs."
                ),
            );
        }
        CanvasAnswer::Text { text, code }
    }

    fn finish(&self, action: Option<BrowserAction>) {
        let changed = action.as_ref().map(|_| self.stamp.next());
        self.change(|state| {
            state.doing = None;
            if let Some(action) = action {
                state.last = Some(action);
            }
            if let Some(changed) = changed {
                state.changed = changed;
            }
        });
    }

    pub(super) async fn act(
        self: &Arc<Self>,
        BrowserAct::Wake: BrowserAct,
    ) -> Result<CanvasAnswer, Text> {
        self.window().await?;
        Ok(CanvasAnswer::Done)
    }

    pub(super) async fn watch(self: &Arc<Self>, viewer: Viewer) -> Result<PipeEnds, Text> {
        let window = self.window().await?;
        let pipe = window
            .watch(viewer)
            .await
            .map_err(|problem| Text::plain(problem.to_string()))?;
        Ok(pipe::carry(pipe))
    }

    fn problem(&self, problem: Text) -> Text {
        let english = problem.to_string();
        let shown = if english.chars().count() > 300 {
            Text::plain(english.chars().take(300).collect::<String>())
        } else {
            problem.clone()
        };
        self.clear_highlight();
        self.change(|state| {
            state.state = BrowserState::Asleep;
            state.getting = None;
            state.doing = None;
            state.problem = Some(shown);
        });
        problem
    }

    pub(super) async fn change_profile(&self) {
        let shared = *self.session.shared.borrow();
        self.change(|state| state.own_sign_ins = shared);
        self.sleep().await;
    }

    pub(super) async fn sleep(&self) {
        let window = self.window.lock().await.take();
        if let Some(window) = window {
            window.close().await;
            window.closed().await;
        }
        let session_id = self.session.id.to_string();
        self.host.remove_window(KEPT_PROFILE, &session_id).await;
        self.host.remove_window(&session_id, &session_id).await;
        self.clear_highlight();
        self.change(|state| {
            state.state = BrowserState::Asleep;
            state.doing = None;
        });
    }

    pub(super) async fn end(&self) {
        self.closed.cancel();
        self.sleep().await;
    }

    pub(super) async fn remove(&self) {
        self.end().await;
        if let Err(problem) = self.host.remove_profile(&self.session.id.to_string()).await {
            tracing::warn!(%problem, "the profile of a closed session stays");
        }
        self.forget_pages().await;
    }

    pub(super) async fn forget_pages(&self) {
        let sockets = self.places.sockets.clone();
        let named = format!("{}.", self.session.id.simple());
        drop(
            tokio::task::spawn_blocking(move || {
                for file in std::fs::read_dir(sockets).into_iter().flatten().flatten() {
                    if file.file_name().to_string_lossy().starts_with(&named) {
                        drop(std::fs::remove_file(file.path()));
                    }
                }
            })
            .await,
        );
    }

    async fn agent_browser(
        &self,
        folder: &Path,
        arguments: &[String],
        driver: &Driver,
        limit: Duration,
    ) -> Result<Run, Text> {
        if !self.places.binary.is_file() {
            return Err(no_agent_browser());
        }
        prepare(&self.places).await?;
        let mut command = agent_browser_command(&self.places.binary, &self.places.sockets);
        // CDP credentials go in the environment, since other processes can read a command line.
        command
            .env(
                "AGENT_BROWSER_CDP_HEADERS",
                serde_json::json!({ "Authorization": driver.authorization() }).to_string(),
            )
            .arg("--cdp")
            .arg(driver.address())
            .arg("--session")
            .arg(self.session.id.simple().to_string())
            .arg("--config")
            .arg(&self.places.config)
            .args(arguments)
            .current_dir(if folder.is_dir() {
                folder
            } else {
                &self.places.sockets
            });
        finished(command, limit).await
    }
}

enum Measured {
    Box((u32, u32, u32, u32), Option<String>),
    Refused(String),
}

struct Remeasure(tokio::task::JoinHandle<()>);

impl Drop for Remeasure {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) async fn highlight_wait(
    closed: &CancellationToken,
    watched: &mut watch::Receiver<bool>,
) -> bool {
    let max = tokio::time::sleep(HIGHLIGHT_MAX_LIMIT);
    tokio::pin!(max);
    let seen = tokio::select! {
        () = closed.cancelled() => return false,
        () = &mut max => false,
        res = watched.wait_for(|seen| *seen) => match res {
            Ok(_) => true,
            Err(_) => return false,
        },
    };
    if seen {
        tokio::select! {
            () = closed.cancelled() => return false,
            () = &mut max => {}
            () = tokio::time::sleep(HIGHLIGHT_WATCHED_LIMIT) => {}
        }
    }
    true
}

async fn follow(browser: Weak<Browser>, window: Window, closed: CancellationToken) {
    let mut state = window.state();
    let mut used = window.used();
    used.borrow_and_update();
    let mut remeasure: Option<Remeasure> = None;
    let Some(initial) = browser.upgrade() else {
        return;
    };
    initial.show(&state.borrow_and_update());
    drop(initial);
    loop {
        tokio::select! {
            () = closed.cancelled() => return,
            () = window.closed() => break,
            changed = state.changed() => {
                if changed.is_err() {
                    break;
                }
                let Some(browser) = browser.upgrade() else {
                    return;
                };
                if browser.show(&state.borrow_and_update()) {
                    let weak = Arc::downgrade(&browser);
                    let resized_window = window.clone();
                    remeasure = Some(Remeasure(tokio::spawn(async move {
                        tokio::time::sleep(RESIZE_DEBOUNCE).await;
                        if let Some(browser) = weak.upgrade() {
                            browser.remeasure_highlight(&resized_window).await;
                        }
                    })));
                }
            }
            acted = used.changed() => {
                if acted.is_err() {
                    break;
                }
                remeasure = None;
                if let Some(browser) = browser.upgrade() {
                    browser.clear_highlight();
                }
            }
        }
    }
    drop(remeasure);
    let Some(browser) = browser.upgrade() else {
        return;
    };
    browser.clear_highlight();
    if window.emptied() {
        (browser.session.last_tab_closed)(Arc::downgrade(&browser));
    } else if window.restarted() {
        browser.change(|state| {
            state.state = BrowserState::Starting;
            state.doing = None;
        });
        (browser.session.restarted)(Arc::downgrade(&browser));
    } else {
        browser.change(|state| {
            state.state = BrowserState::Asleep;
            state.doing = None;
        });
    }
}

fn cut(text: &str, most: usize) -> String {
    text[..text.floor_char_boundary(most)].to_owned()
}

pub(super) fn kept_address(tabs: &[shared_browser::Tab]) -> Option<&str> {
    tabs.iter()
        .find(|tab| tab.active)
        .map(|tab| tab.address.as_str())
        .filter(|address| address.starts_with("http") && address.len() <= MOST_KEPT_ADDRESS)
}

fn refused_error(refused: &str) -> Text {
    Text::plain(format!(
        "Kodosi runs the browser of this session, so {refused} is not available here. Use the other commands."
    ))
}

fn matches_flag(word: &str, flag: &str) -> bool {
    if word == flag {
        return true;
    }
    if flag.starts_with("--") {
        return word
            .strip_prefix(flag)
            .is_some_and(|rest| rest.starts_with('='));
    }
    if let Some(short) = flag.strip_prefix('-')
        && short.len() == 1
        && let Some(rest) = word.strip_prefix('-')
        && !rest.starts_with('-')
    {
        if rest.starts_with(short) {
            return true;
        }
        let attached_value = matches!(rest.as_bytes().first().copied(), Some(b's' | b'd' | b'o'));
        if !attached_value
            && let Some(group) = rest.split('=').next()
            && group.bytes().all(|byte| byte.is_ascii_alphabetic())
        {
            return group.contains(short);
        }
    }
    false
}

/// Read the command and its operands without copying a script or the text being typed.
fn positional(arguments: &[String]) -> impl Iterator<Item = &str> {
    let mut rest = arguments.iter().map(String::as_str).peekable();
    let mut literal = false;
    let mut command = false;
    std::iter::from_fn(move || {
        loop {
            let word = rest.next()?;
            if literal || !word.starts_with('-') || (command && word.parse::<i32>().is_ok()) {
                command = true;
                return Some(word);
            }
            if word == "--" {
                literal = true;
            } else if GLOBAL_VALUE_FLAGS.contains(&word)
                || (command && ACTION_VALUE_FLAGS.contains(&word))
            {
                rest.next()?;
            } else if matches!(rest.peek(), Some(&("true" | "false")))
                && matches!(
                    word,
                    "--json"
                        | "--webgpu"
                        | "--no-webmcp"
                        | "--ignore-https-errors"
                        | "--allow-file-access"
                        | "--hide-scrollbars"
                        | "--no-auto-connect"
                        | "--pin-tab"
                        | "--no-pin-tab"
                        | "--no-ca-cert"
                        | "--use-system-ca"
                        | "--annotate"
                        | "--content-boundaries"
                        | "--relaunch"
                        | "-v"
                        | "--verbose"
                        | "-q"
                        | "--quiet"
                        | "--offline"
                        | "--quick"
                        | "--fix"
                )
            {
                rest.next();
            }
        }
    })
}

pub(super) fn refused(arguments: &[String]) -> Option<&str> {
    let subcommand = positional(arguments).next();
    let closing = matches!(subcommand, Some("close" | "quit" | "exit"));
    for word in arguments.iter().take_while(|word| *word != "--") {
        if let Some(flag) = NOT_HERE_FLAGS
            .iter()
            .copied()
            .find(|flag| matches_flag(word, flag))
        {
            return Some(flag);
        }
        if closing
            && (matches_flag(word, "--all")
                || word == "-a"
                || word.starts_with("-a=")
                || (word.starts_with('-') && !word.starts_with("--") && word[1..].contains('a')))
        {
            return Some(word.as_str());
        }
    }
    subcommand.filter(|command| NOT_HERE_COMMANDS.contains(command))
}

fn asked(arguments: &[String]) -> &str {
    positional(arguments).next().unwrap_or_default()
}

pub(super) fn is_highlight(arguments: &[String]) -> bool {
    asked(arguments) == "highlight"
}

fn page_url(list: &[BrowserTab]) -> Option<&str> {
    list.iter().find(|tab| tab.active).map(|tab| page(&tab.url))
}

fn page(address: &str) -> &str {
    let address = &address[..address.floor_char_boundary(super::MOST_URL)];
    address.split('#').next().unwrap_or(address)
}

pub(crate) fn answers_alone(arguments: &[String]) -> bool {
    if refused(arguments).is_some() {
        return false;
    }
    arguments.is_empty()
        || matches!(asked(arguments), "help" | "skills")
        || arguments
            .iter()
            .take_while(|word| *word != "--")
            .any(|word| matches!(word.as_str(), "--help" | "-h" | "--version" | "-V"))
}

pub(crate) async fn answer_alone(
    data_root: &Path,
    arguments: &[String],
) -> Result<(String, i32), Text> {
    if let Some(refused) = refused(arguments) {
        return Err(refused_error(refused));
    }
    let asked = asked(arguments);
    if asked == "skills" {
        return Ok((crate::agents::CANVAS_SKILL.to_owned(), 0));
    }
    let binary = agent_browser();
    if !binary.is_file() {
        return Err(no_agent_browser());
    }
    let mut command = agent_browser_command(&binary, &sockets(data_root));
    if asked == "help" {
        command
            .args(arguments.iter().filter(|word| *word != "help"))
            .arg("--help");
    } else {
        command.args(arguments);
    }
    let run = finished(command, QUICK_LIMIT).await?;
    if arguments
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| matches!(word.as_str(), "--version" | "-V"))
    {
        return Ok((run.output, run.code));
    }
    Ok((
        format!("{}\n\n{}", help_in_kodosi(), run.output.trim_start()),
        run.code,
    ))
}

fn help_in_kodosi() -> String {
    let all = NOT_HERE_FLAGS
        .iter()
        .chain(NOT_HERE_COMMANDS.iter())
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "In Kodosi:\n\
         - Write `kodosi browser` where this help writes `agent-browser`.\n\
         - `kodosi browser skills` gives Kodosi's guide to this browser, as `kodosi skill canvas` does.\n\
         - Kodosi runs the browser of this session, so these are not available here: {all}, close --all."
    )
}

async fn read_most(
    pipe: Option<impl tokio::io::AsyncRead + Unpin>,
) -> std::io::Result<(Vec<u8>, bool)> {
    use tokio::io::AsyncReadExt as _;

    let mut kept = Vec::new();
    let Some(mut pipe) = pipe else {
        return Ok((kept, false));
    };
    (&mut pipe)
        .take(MOST_READ as u64)
        .read_to_end(&mut kept)
        .await?;
    let rest = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await?;
    Ok((kept, rest > 0))
}

pub(super) async fn finished(
    mut command: tokio::process::Command,
    limit: Duration,
) -> Result<Run, Text> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Text::plain(format!("agent-browser did not start: {error}")))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (status, (output, output_cut), (errors, errors_cut)) = tokio::time::timeout(limit, async {
        tokio::try_join!(child.wait(), read_most(stdout), read_most(stderr))
    })
    .await
    .map_err(|_| {
        Text::plain(format!(
            "agent-browser did not answer in {} s.",
            limit.as_secs()
        ))
    })?
    .map_err(|error| Text::plain(format!("agent-browser failed: {error}")))?;
    let mut text = String::from_utf8_lossy_owned(output);
    let errors = String::from_utf8_lossy(&errors);
    if !errors.trim().is_empty() {
        push_line(&mut text, errors.trim_end());
    }
    if output_cut || errors_cut || text.len() > MOST_OUTPUT {
        text.truncate(text.floor_char_boundary(MOST_OUTPUT));
        text.push_str("\n…");
    }
    Ok(Run {
        code: status.code().unwrap_or(1),
        output: text.trim_end().to_owned(),
    })
}

fn agent_browser_command(binary: &Path, sockets: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(binary);
    for (variable, _) in std::env::vars_os() {
        if variable.to_string_lossy().starts_with("AGENT_BROWSER_") {
            command.env_remove(variable);
        }
    }
    command
        .env("AGENT_BROWSER_SOCKET_DIR", sockets)
        .env("AGENT_BROWSER_IDLE_TIMEOUT_MS", DAEMON_IDLE_MS)
        .env("AGENT_BROWSER_NO_VERSION_CHECK", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    kodosi_os::process::without_terminal(command.as_std_mut());
    command
}

async fn prepare(places: &Places) -> Result<(), Text> {
    let config = places.config.clone();
    let sockets = places.sockets.clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        kodosi_os::fs::create_private_dir(&sockets)?;
        if let Some(folder) = config.parent() {
            kodosi_os::fs::create_private_dir(folder)?;
        }
        if !config.is_file() {
            kodosi_os::fs::write_private(&config, b"{}\n")?;
        }
        Ok(())
    })
    .await
    .map_err(|_| Text::plain("The browser folder could not be made."))?
    .map_err(|error| Text::plain(format!("The browser folder could not be made: {error}")))
}

/// One interpretation for the live pointer, the last action and Dosi's step.
pub(crate) struct BrowserCommand<'a> {
    name: &'a str,
    operand: Option<&'a str>,
    pub(super) doing: Option<(BrowserDoingKind, Option<&'a str>)>,
}

impl<'a> BrowserCommand<'a> {
    pub(crate) fn parse(arguments: &'a [String]) -> Self {
        use BrowserDoingKind::{Click, Open, Other, Read, Scroll, Type, Wait};

        let mut rest = positional(arguments);
        let name = rest.next().unwrap_or_default();
        let operand = rest.next();
        let doing = match name {
            "open" | "goto" | "navigate" | "back" | "forward" | "reload" => Some((Open, None)),
            "tab" if operand.is_none() => Some((Read, None)),
            "tab" => Some((Open, None)),
            "click" | "dblclick" | "check" | "uncheck" | "hover" | "focus" | "select" | "drag"
            | "upload" | "tap" => Some((Click, operand)),
            "fill" | "type" => Some((Type, operand)),
            "press" | "key" | "keyboard" | "keydown" | "keyup" => Some((Type, None)),
            "scrollintoview" => Some((Scroll, operand)),
            "scroll" | "swipe" => Some((Scroll, None)),
            "find" => {
                // find nth <index> <selector> [action], or find <locator> <value> [action].
                let action = rest.nth(if operand == Some("nth") { 2 } else { 1 });
                let kind = match action {
                    Some("fill" | "type" | "press") => Type,
                    None
                    | Some(
                        "click" | "dblclick" | "check" | "uncheck" | "hover" | "focus" | "select"
                        | "clear" | "drag" | "upload" | "tap",
                    ) => Click,
                    _ => Read,
                };
                Some((kind, None))
            }
            "snapshot" | "get" | "is" | "screenshot" | "console" | "errors" | "pdf" => {
                Some((Read, None))
            }
            "wait" => Some((Wait, None)),
            "" | "session" | "close" => None,
            _ => Some((Other, None)),
        };
        Self {
            name,
            operand,
            doing,
        }
    }

    fn acting(&self) -> bool {
        self.doing.is_some_and(|(kind, _)| {
            !matches!(kind, BrowserDoingKind::Read | BrowserDoingKind::Wait)
        })
    }

    pub(crate) fn opened(&self) -> Option<String> {
        if !matches!(self.name, "open" | "goto" | "navigate") {
            return None;
        }
        let address = url::Url::parse(self.operand?).ok()?;
        matches!(address.scheme(), "http" | "https").then(|| address.origin().ascii_serialization())
    }

    /// Only expose the site or a numbered element. Even a selector or a batch can contain secrets.
    pub(crate) fn words(&self) -> String {
        if let Some(site) = self.opened() {
            return cut(&format!("{} {site}", self.name), 80);
        }
        if (self.name == "highlight"
            || matches!(
                self.doing,
                Some((BrowserDoingKind::Click | BrowserDoingKind::Scroll, Some(_)))
            ))
            && let Some(target) = self.operand
            && let Some(number) = target
                .strip_prefix("@e")
                .or_else(|| target.strip_prefix('e'))
            && !number.is_empty()
            && number.len() <= 10
            && number.bytes().all(|n| n.is_ascii_digit())
        {
            return format!("{} {target}", self.name);
        }
        cut(self.name, 80)
    }
}

pub(super) fn middle(output: &str, width: u32, height: u32) -> Option<BrowserPoint> {
    let found = serde_json::from_str::<Value>(output.trim()).ok()?;
    let side = |name: &str| {
        found["data"][name]
            .as_f64()
            .filter(|value| value.is_finite())
    };
    let x = side("x")? + side("width")? / 2.0;
    let y = side("y")? + side("height")? / 2.0;
    (x >= 0.0 && y >= 0.0 && x < f64::from(width) && y < f64::from(height)).then_some(
        BrowserPoint {
            x: x as u32,
            y: y as u32,
        },
    )
}

#[derive(Debug, PartialEq)]
enum FrameOffset {
    Offset {
        dx: f64,
        dy: f64,
        page: Option<String>,
    },
    CrossOrigin,
}

impl FrameOffset {
    const UNKNOWN: Self = Self::Offset {
        dx: 0.0,
        dy: 0.0,
        page: None,
    };
}

fn parse_frame_offset(output: &str) -> FrameOffset {
    let Ok(found) = serde_json::from_str::<Value>(output.trim()) else {
        return FrameOffset::UNKNOWN;
    };
    let result = if found["data"]["result"].is_object() {
        &found["data"]["result"]
    } else {
        &found["data"]
    };
    if result["crossOrigin"].as_bool() == Some(true) {
        return FrameOffset::CrossOrigin;
    }
    let dx = result["x"]
        .as_f64()
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let dy = result["y"]
        .as_f64()
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let page = result["page"].as_str().map(|href| page(href).to_owned());
    FrameOffset::Offset { dx, dy, page }
}

type RawBox = (f64, f64, f64, f64);

fn raw_box(output: &str) -> Option<RawBox> {
    let found = serde_json::from_str::<Value>(output.trim()).ok()?;
    let side = |name: &str| {
        found["data"][name]
            .as_f64()
            .filter(|value| value.is_finite())
    };
    Some((side("x")?, side("y")?, side("width")?, side("height")?))
}

fn raw_settled(first: RawBox, second: RawBox) -> bool {
    (first.0 - second.0).abs() <= 2.0
        && (first.1 - second.1).abs() <= 2.0
        && (first.2 - second.2).abs() <= 2.0
        && (first.3 - second.3).abs() <= 2.0
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bounds are clamped inside the positive viewport limits"
)]
fn bounds(output: &str, dx: f64, dy: f64, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let found = serde_json::from_str::<Value>(output.trim()).ok()?;
    let side = |name: &str| {
        found["data"][name]
            .as_f64()
            .filter(|value| value.is_finite())
    };
    let x = side("x")? + dx;
    let y = side("y")? + dy;
    let box_width = side("width")?;
    let box_height = side("height")?;
    if box_width <= 0.0 || box_height <= 0.0 || width == 0 || height == 0 {
        return None;
    }
    let max_x = f64::from(width.min(super::MOST_SIDE));
    let max_y = f64::from(height.min(super::MOST_SIDE));
    let left = x.clamp(0.0, max_x);
    let top = y.clamp(0.0, max_y);
    let right = (x + box_width).clamp(0.0, max_x);
    let bottom = (y + box_height).clamp(0.0, max_y);
    if right - left < 1.0 || bottom - top < 1.0 {
        return None;
    }
    let left_px = left.floor().min(max_x - 1.0) as u32;
    let top_px = top.floor().min(max_y - 1.0) as u32;
    let right_px = right.ceil().min(max_x) as u32;
    let bottom_px = bottom.ceil().min(max_y) as u32;
    let clamped_width = right_px.saturating_sub(left_px);
    let clamped_height = bottom_px.saturating_sub(top_px);
    (clamped_width > 0 && clamped_height > 0).then_some((
        left_px,
        top_px,
        clamped_width,
        clamped_height,
    ))
}

fn push_line(text: &mut String, line: &str) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
}

pub(super) async fn close_left(data_root: &Path) {
    let sockets = sockets(data_root);
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(sockets)).await);
}

pub(super) fn left_profiles(data_root: &Path, returning: &HashSet<Uuid>) -> Vec<PathBuf> {
    let profiles = data_root.join("browser").join("profiles");
    let roots = std::iter::once(profiles.clone()).chain(shared_browser::profile_cache(&profiles));
    roots
        .flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten())
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry
                    .file_name()
                    .to_str()
                    .and_then(|name| Uuid::parse_str(name).ok())
                    .is_some_and(|id| !returning.contains(&id))
        })
        .map(|entry| entry.path())
        .collect()
}

impl Viewed for shared_browser::Pipe {
    // Keep backpressure at the browser mailbox, where stale sound can
    // expire and superseded pictures can still be retired.
    const OUTGOING: usize = 4;

    async fn send(&self, message: Vec<u8>) -> bool {
        Self::send(self, &message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        Self::receive(self).await.map(Into::into)
    }
}
