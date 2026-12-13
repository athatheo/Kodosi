use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    os::raw::c_int,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use cef::*;
use shared_browser::{
    Dialog, MenuItem,
    link::{EngineTab, FromEngine, MOST_ICON, ToEngine},
};
use stream::Size;
use stream_encode::{Encoder, Settings};

use crate::layer::Layer;
use crate::{client, filters, link::Link, renderer};

const REPORT_INTERVAL: Duration = Duration::from_millis(50);
const QUIT_LIMIT_MS: i64 = 3000;
const SETTLE_LIMIT_MS: i64 = 1000;
const STARTUP_MS: i64 = 750;
const REPAINT_MS: i64 = 33;
const PAGE_SCALE: f32 = 1.0;
const RELOAD_WAIT: Duration = Duration::from_mins(1);
pub(crate) const OPAQUE_WHITE: u32 = 0xFFFF_FFFF;
const SEEN_FRAME_RATE: c_int = 60;
const UNSEEN_FRAME_RATE: c_int = 4;
// An audible background tab can stay visible to the compositor until
// Chromium releases its loopback stream. A long interval also delays
// the first animation after switching back. Keep that interval at 50 ms.
const BACKGROUND_FRAME_RATE: c_int = 20;

static BLOCKED_REPORT: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

pub(crate) fn app() -> App {
    AppBuilder::new(Switches)
}

#[derive(Clone)]
struct Switches;

wrap_app! {
    struct AppBuilder {
        switches: Switches,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefStringUtf16>,
            command_line: Option<&mut CommandLine>,
        ) {
            let (None, Some(command_line)) = (process_type, command_line) else {
                return;
            };
            // CEF must still receive WebContents audio. Chromium's null output
            // keeps it off the host's speakers, including unobserved tabs.
            command_line.append_switch(Some(&"disable-audio-output".into()));
            command_line.append_switch(Some(&"hide-crash-restore-bubble".into()));
            if cfg!(target_os = "linux") {
                command_line.append_switch_with_value(
                    Some(&"ozone-platform".into()),
                    Some(&"headless".into()),
                );
            }
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(renderer::handler())
        }
    }
}

pub(crate) fn start(link: Link) {
    link.send(&FromEngine::Encodes {
        codecs: Encoder::encodable(),
    });
    ENGINE.set(Some(Engine::new(link)));
}

pub(crate) fn post(command: ToEngine) {
    let mut task = CommandTaskBuilder::new(Arc::new(Mutex::new(Some(command))));
    post_task(ThreadId::UI, Some(&mut task));
}

wrap_task! {
    struct CommandTaskBuilder {
        command: Arc<Mutex<Option<ToEngine>>>,
    }

    impl Task {
        fn execute(&self) {
            let command = self.command.lock().ok().and_then(|mut command| command.take());
            if let Some(command) = command {
                run(command);
            }
        }
    }
}

pub(crate) fn blocked_soon() {
    if !BLOCKED_REPORT.swap(true, Ordering::AcqRel) {
        let mut task = BlockedTaskBuilder::new();
        post_task(ThreadId::UI, Some(&mut task));
    }
}

wrap_task! {
    struct BlockedTaskBuilder;

    impl Task {
        fn execute(&self) {
            BLOCKED_REPORT.store(false, Ordering::Release);
            with(|engine| engine.report_soon());
        }
    }
}

wrap_task! {
    struct ReportTaskBuilder;

    impl Task {
        fn execute(&self) {
            with(|engine| match engine.reports.wake(Instant::now()) {
                Some(Duration::ZERO) => engine.report(),
                Some(_) => engine.report_soon(),
                None => {}
            });
        }
    }
}

wrap_task! {
    struct EndTaskBuilder;

    impl Task {
        fn execute(&self) {
            quit_message_loop();
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn redraw(window: i64, delay_ms: i64) -> bool {
    let mut task = RedrawTaskBuilder::new(window);
    post_delayed_task(ThreadId::UI, Some(&mut task), delay_ms) != 0
}

#[cfg(target_os = "macos")]
wrap_task! {
    struct RedrawTaskBuilder {
        window: i64,
    }

    impl Task {
        fn execute(&self) {
            let browser = with(|engine| {
                let shared = engine.shared_of(self.window)?;
                let tab = shared.layer.borrow_mut().as_mut()?.take_redraw()?;
                engine.browser_of(tab)
            })
            .flatten();
            if let Some(host) = browser.and_then(|browser| browser.host()) {
                host.invalidate(PaintElementType::VIEW);
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn look_at_stills(window: i64, delay_ms: i64) {
    let mut task = StillsTaskBuilder::new(window);
    post_delayed_task(ThreadId::UI, Some(&mut task), delay_ms);
}

#[cfg(target_os = "macos")]
wrap_task! {
    struct StillsTaskBuilder {
        window: i64,
    }

    impl Task {
        fn execute(&self) {
            with(|engine| {
                let shared = engine.shared_of(self.window)?;
                shared.layer.borrow_mut().as_mut()?.looked();
                Some(())
            });
        }
    }
}

/// A CEF call inside `work` can run a handler that calls `with` again, which then returns `None`.
pub(crate) fn with<R>(work: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|engine| {
        let mut engine = engine.try_borrow_mut().ok()?;
        engine.as_mut().map(work)
    })
}

pub(crate) struct Shared {
    pub size: Cell<Size>,
    pub sound: crate::sound::Output,
    settling: Cell<Option<Settling>>,
    pub capture: RefCell<Option<Capture>>,
    pub layer: RefCell<Option<Layer>>,
}

pub(crate) struct Capture {
    pub tab: i64,
    pub encoder: Encoder,
}

#[derive(Clone, Copy)]
struct Settling {
    started: Instant,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    Preview(i64),
    Drawn,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Painting {
    Memory,
    #[cfg(target_os = "macos")]
    Surface,
}

impl Shared {
    fn new(size: Size) -> Rc<Self> {
        Rc::new(Self {
            size: Cell::new(size),
            sound: Default::default(),
            settling: Cell::default(),
            capture: RefCell::default(),
            layer: RefCell::default(),
        })
    }

    fn seen(&self) -> bool {
        self.layer
            .borrow()
            .as_ref()
            .is_some_and(|layer| layer.tab.is_some())
            || self.capture.borrow().is_some()
    }

    fn displays(&self, tab: i64) -> bool {
        self.capture
            .borrow()
            .as_ref()
            .is_some_and(|capture| capture.tab == tab)
            || self
                .layer
                .borrow()
                .as_ref()
                .is_some_and(|layer| layer.tab == Some(tab))
    }

    // Resize can arrive before either display path starts. Keep the pending
    // viewport with the window, including while the encoder is being replaced.
    fn resize(&self, size: Size, started: Instant) -> bool {
        if self.size.replace(size) == size {
            return false;
        }
        self.settling.set(Some(Settling {
            started,
            phase: Phase::Waiting,
        }));
        true
    }

    pub(crate) fn takes(&self, tab: i64, width: usize, height: usize, painting: Painting) -> bool {
        let Some(mut settling) = self.settling.get() else {
            return true;
        };
        if !drawn_at(self.size.get(), width, height) {
            return false;
        }
        if settling.phase == Phase::Drawn {
            return true;
        }
        if !self.displays(tab) {
            return false;
        }
        settling.phase = settling.next(tab, painting);
        self.settling.set(Some(settling));
        if settling.phase == Phase::Preview(tab) {
            // A static page may not paint again after the scaled preview.
            let mut task = RepaintTaskBuilder::new(tab, settling.started);
            post_delayed_task(ThreadId::UI, Some(&mut task), REPAINT_MS);
            return false;
        }
        true
    }

    fn waits_for_page(&self) -> bool {
        self.settling
            .get()
            .is_some_and(|settling| settling.phase != Phase::Drawn)
    }

    fn finish_resize(&self, started: Instant) -> bool {
        let Some(current) = self.settling.get().filter(|state| state.started == started) else {
            return false;
        };
        self.settling.set(None);
        current.phase != Phase::Drawn
    }
}

impl Settling {
    fn next(self, tab: i64, painting: Painting) -> Phase {
        if painting == Painting::Memory
            && self.phase != Phase::Preview(tab)
            && self.phase != Phase::Drawn
        {
            Phase::Preview(tab)
        } else {
            Phase::Drawn
        }
    }
}

pub(crate) fn drawn_at(size: Size, width: usize, height: usize) -> bool {
    // CEF uses gfx::ScaleToCeiledSize with single-precision multiplication.
    // Widening 1.1f before multiplying by 1000 would expect 1101, not 1100.
    let pixels = |points: u32| (points as f32 * size.scale).ceil() as usize;
    (width, height) == (pixels(size.width), pixels(size.height))
}

wrap_task! {
    struct RepaintTaskBuilder {
        tab: i64,
        started: Instant,
    }

    impl Task {
        fn execute(&self) {
            let browser = with(|engine| {
                let tab = engine.tabs.get(&self.tab)?;
                let window = engine.windows.get(&tab.window)?;
                let settling = window.shared.settling.get()?;
                (settling.started == self.started
                    && settling.phase == Phase::Preview(self.tab)
                    && window.focus.active == Some(self.tab)
                    && window.shared.displays(self.tab))
                    .then(|| tab.browser.clone())
            })
            .flatten();
            if let Some(host) = browser.and_then(|browser| browser.host()) {
                host.invalidate(PaintElementType::VIEW);
            }
        }
    }
}

wrap_task! {
    struct SettleTaskBuilder {
        window: i64,
        started: Instant,
    }

    impl Task {
        fn execute(&self) {
            let browser = with(|engine| {
                let window = engine.windows.get(&self.window)?;
                if !window.shared.finish_resize(self.started) || !window.shared.seen() {
                    return None;
                }
                engine.browser_of(window.focus.active?)
            })
            .flatten();
            if let Some(host) = browser.and_then(|browser| browser.host()) {
                host.invalidate(PaintElementType::VIEW);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Tab {
        window: i64,
        opener: Option<i64>,
        ask: Option<i64>,
        focus: Option<u64>,
    },
    Page {
        page: i64,
    },
}

// Tab creation is asynchronous. Honor the latest request for focus even
// when popups and user-created tabs finish in a different order.
#[derive(Default)]
struct Focus {
    active: Option<i64>,
    revision: u64,
}

impl Focus {
    fn request(&mut self) -> u64 {
        self.revision = self.revision.wrapping_add(1);
        self.revision
    }

    fn select(&mut self, tab: i64) -> TabChange {
        self.request();
        if self.active == Some(tab) {
            return TabChange::default();
        }
        self.switch_to(tab)
    }

    fn created(&mut self, tab: i64, requested: Option<u64>) -> TabChange {
        if self.active.is_none() || requested == Some(self.revision) {
            self.switch_to(tab)
        } else {
            TabChange {
                hide: Some(tab),
                show: None,
            }
        }
    }

    fn switch_to(&mut self, tab: i64) -> TabChange {
        TabChange {
            hide: self.active.replace(tab),
            show: Some(tab),
        }
    }
}

// Run CEF calls after releasing the engine borrow. Blur the outgoing tab
// before focusing its replacement, leaving unrelated tabs and windows alone.
#[derive(Debug, Default, PartialEq, Eq)]
struct TabChange {
    hide: Option<i64>,
    show: Option<i64>,
}

impl TabChange {
    fn apply(self) {
        if let Some(tab) = self.hide
            && let Some(host) = tab_host(tab)
        {
            host.set_focus(0);
            host.was_hidden(1);
            host.set_windowless_frame_rate(BACKGROUND_FRAME_RATE);
        }
        if let Some(tab) = self.show {
            show_tab(tab);
        }
    }
}

fn show_tab(tab: i64) {
    if let Some(host) = tab_host(tab) {
        host.set_windowless_frame_rate(SEEN_FRAME_RATE);
        host.was_hidden(0);
        host.set_focus(1);
        // Creation precedes the first watch. Starting at the background rate
        // can leave the viewer waiting a full interval for its own layout.
        if let Some(window) = with(|engine| {
            let window = engine.tabs.get(&tab)?.window;
            (!engine.shared_of(window)?.seen()).then_some(window)
        })
        .flatten()
        {
            let mut task = StartupTaskBuilder::new(tab);
            if post_delayed_task(ThreadId::UI, Some(&mut task), STARTUP_MS) == 0 {
                draw_rate(window);
            }
        }
    }
}

fn tab_host(tab: i64) -> Option<BrowserHost> {
    with(|engine| engine.browser_of(tab)).flatten()?.host()
}

struct Window {
    shared: Rc<Shared>,
    focus: Focus,
    closing: bool,
}

struct Tab {
    browser: Browser,
    window: i64,
    opener: Option<i64>,
    ask: Option<i64>,
    ended: Option<Instant>,
    dialog: Option<JsdialogCallback>,
    target: Option<String>,
    title: String,
    address: String,
    loading: bool,
    shape: String,
    icon: String,
    observer: Option<Registration>,
}

struct Page {
    browser: Option<Browser>,
    observer: Option<Registration>,
    shared: Rc<Shared>,
    closing: bool,
}

// Coalesce changes from the current UI turn and rate-limit continuous
// updates. An idle window should not pay the interval on its first change.
#[derive(Default)]
struct Reports {
    pending: bool,
    posted: bool,
    next: Option<Instant>,
}

impl Reports {
    fn wait(&self, now: Instant) -> Duration {
        self.next
            .map_or(Duration::ZERO, |at| at.saturating_duration_since(now))
    }

    fn request(&mut self, now: Instant) -> Option<Duration> {
        self.pending = true;
        if self.posted {
            return None;
        }
        self.posted = true;
        Some(self.wait(now))
    }

    fn wake(&mut self, now: Instant) -> Option<Duration> {
        self.posted = false;
        self.pending.then(|| self.wait(now))
    }

    fn sent(&mut self, now: Instant) {
        // A selection or icon can flush ahead of an outstanding task.
        self.pending = false;
        self.next = Some(now + REPORT_INTERVAL);
    }
}

pub(crate) struct Engine {
    link: Link,
    windows: BTreeMap<i64, Window>,
    tabs: BTreeMap<i64, Tab>,
    pages: HashMap<i64, Page>,
    page_of_browser: HashMap<i64, i64>,
    frames: HashMap<i64, (i64, String)>,
    frame_handles: HashMap<(i64, String), i64>,
    next_frame: i64,
    next_message: c_int,
    reports: Reports,
    quitting: bool,
    page_context: Option<RequestContext>,
}

impl Engine {
    fn new(link: Link) -> Self {
        Self {
            link,
            windows: BTreeMap::new(),
            tabs: BTreeMap::new(),
            pages: HashMap::new(),
            page_of_browser: HashMap::new(),
            frames: HashMap::new(),
            frame_handles: HashMap::new(),
            next_frame: 1,
            next_message: 1,
            reports: Reports::default(),
            quitting: false,
            page_context: None,
        }
    }

    pub(crate) fn link(&self) -> &Link {
        &self.link
    }

    fn shared_of(&self, window: i64) -> Option<Rc<Shared>> {
        self.windows
            .get(&window)
            .map(|window| window.shared.clone())
    }

    fn browsers_of(&self, window: i64) -> Vec<Browser> {
        self.tabs
            .values()
            .filter(|tab| tab.window == window)
            .map(|tab| tab.browser.clone())
            .collect()
    }

    fn browser_of(&self, tab: i64) -> Option<Browser> {
        self.tabs.get(&tab).map(|tab| tab.browser.clone())
    }

    pub(crate) fn prepare_sound(&self, tab: i64) -> bool {
        self.tabs
            .get(&tab)
            .and_then(|tab| self.windows.get(&tab.window))
            .is_some_and(|window| {
                !window.closing
                    && window.focus.active == Some(tab)
                    && window
                        .shared
                        .sound
                        .prepare(tab, window.shared.displays(tab))
            })
    }

    fn report_soon(&mut self) {
        let Some(wait) = self.reports.request(Instant::now()) else {
            return;
        };
        let mut task = ReportTaskBuilder::new();
        let posted = if wait.is_zero() {
            post_task(ThreadId::UI, Some(&mut task))
        } else {
            let delay = i64::try_from(wait.as_nanos().div_ceil(1_000_000)).unwrap_or(i64::MAX);
            post_delayed_task(ThreadId::UI, Some(&mut task), delay)
        };
        if posted == 0 {
            self.reports.posted = false;
        }
    }

    fn report(&mut self) {
        self.reports.sent(Instant::now());
        // The host needs the request identity before the matching tab list.
        // Keep it on the tab until the bounded report queue accepts it.
        for tab in self.tabs.values_mut() {
            if let (Some(ask), Some(target)) = (tab.ask, &tab.target) {
                if !self.link.send(&FromEngine::TabOpened {
                    ask,
                    target: target.clone(),
                }) {
                    self.report_soon();
                    return;
                }
                tab.ask = None;
            }
        }
        let tabs = self
            .tabs
            .iter()
            .map(|(id, tab)| EngineTab {
                id: *id,
                window: tab.window,
                target: tab.target.clone(),
                title: tab.title.clone(),
                address: tab.address.clone(),
                selection: self
                    .windows
                    .get(&tab.window)
                    .filter(|window| window.focus.active == Some(*id) && !window.closing)
                    .map(|window| window.shared.sound.selection()),
                loading: tab.loading,
                blocked: filters::blocked(*id),
            })
            .collect();
        if !self.link.tabs(tabs) {
            self.report_soon();
        }
    }

    fn message_id(&mut self) -> c_int {
        let id = self.next_message;
        self.next_message = self.next_message.wrapping_add(1).max(1);
        id
    }

    pub(crate) fn place_popup(
        &mut self,
        opener: i64,
        disposition: WindowOpenDisposition,
    ) -> Option<(Origin, Rc<Shared>)> {
        let window = self.tabs.get(&opener)?.window;
        let known = self
            .windows
            .get_mut(&window)
            .filter(|known| !known.closing)?;
        let focus = (disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB)
            .then(|| known.focus.request());
        Some((
            Origin::Tab {
                window,
                opener: Some(opener),
                ask: None,
                focus,
            },
            known.shared.clone(),
        ))
    }

    fn created(&mut self, browser: &Browser, origin: Origin) -> Option<(c_int, TabChange)> {
        let mut change = TabChange::default();
        let id = i64::from(browser.identifier());
        let quitting = self.quitting;
        let kept = match origin {
            Origin::Tab {
                window,
                opener,
                ask,
                focus,
            } => {
                let kept = match self.windows.get_mut(&window) {
                    Some(known) if !known.closing && !quitting => {
                        change = known.focus.created(id, focus);
                        if change.show.is_some() {
                            known.shared.sound.retire();
                        }
                        true
                    }
                    _ => false,
                };
                self.tabs.insert(
                    id,
                    Tab {
                        browser: browser.clone(),
                        window,
                        opener,
                        ask,
                        ended: None,
                        dialog: None,
                        target: None,
                        title: String::new(),
                        address: String::new(),
                        loading: true,
                        shape: String::new(),
                        icon: String::new(),
                        observer: None,
                    },
                );
                self.report_soon();
                kept
            }
            Origin::Page { page } => {
                self.page_of_browser.insert(id, page);
                match self.pages.get_mut(&page) {
                    Some(known) if !known.closing && !quitting => {
                        known.browser = Some(browser.clone());
                        true
                    }
                    _ => false,
                }
            }
        };
        kept.then(|| (self.message_id(), change))
    }

    pub(crate) fn observing(&mut self, browser: i64, registration: Option<Registration>) {
        if let Some(tab) = self.tabs.get_mut(&browser) {
            tab.observer = registration;
        } else if let Some(page) = self
            .page_of_browser
            .get(&browser)
            .and_then(|page| self.pages.get_mut(page))
        {
            page.observer = registration;
        }
    }

    pub(crate) fn target_known(&mut self, browser: i64, target: String) {
        if let Some(tab) = self.tabs.get_mut(&browser) {
            tab.target = Some(target);
            tab.observer = None;
            if tab.ask.is_some() {
                self.report();
            } else {
                self.report_soon();
            }
        } else if let Some(page) = self.page_of_browser.get(&browser).copied() {
            if let Some(known) = self.pages.get_mut(&page) {
                known.observer = None;
            }
            self.link.send(&FromEngine::PageOpened { page, target });
        }
    }

    fn closed(&mut self, browser: i64) -> Closed {
        filters::reset(browser);
        let Some(tab) = self.tabs.remove(&browser) else {
            if let Some(page) = self.page_of_browser.remove(&browser) {
                self.pages.remove(&page);
            }
            return Closed {
                show: None,
                end: self.ended(),
            };
        };
        if tab.dialog.is_some() {
            self.link.send(&FromEngine::DialogClosed { tab: browser });
        }
        self.frame_handles.retain(|(tab, _), _| *tab != browser);
        self.frames.retain(|_, (tab, _)| *tab != browser);
        let in_window = |id: &i64| {
            self.tabs
                .get(id)
                .is_some_and(|other| other.window == tab.window)
        };
        let next = tab.opener.filter(in_window).or_else(|| {
            self.tabs
                .iter()
                .rev()
                .find(|(_, other)| other.window == tab.window)
                .map(|(id, _)| *id)
        });
        let mut gone = false;
        let mut changed = false;
        let mut show = None;
        if let Some(window) = self.windows.get_mut(&tab.window) {
            if window.focus.active == Some(browser) {
                window.focus.active = next;
                window.shared.sound.retire();
                changed = true;
                if !window.closing {
                    show = next;
                }
            }
            let capturing = window
                .shared
                .capture
                .borrow()
                .as_ref()
                .is_some_and(|capture| capture.tab == browser);
            if capturing {
                self.link.stop(tab.window, false);
                window.shared.capture.borrow_mut().take();
            }
            gone = window.closing && next.is_none();
        }
        if gone {
            self.windows.remove(&tab.window);
        }
        if changed {
            self.report();
        } else {
            self.report_soon();
        }
        Closed {
            show,
            end: self.ended(),
        }
    }

    fn ended(&self) -> bool {
        self.quitting && self.tabs.is_empty() && self.page_of_browser.is_empty()
    }

    fn close_window(&mut self, window: i64) -> Vec<Browser> {
        let Some(known) = self.windows.get_mut(&window) else {
            return Vec::new();
        };
        known.closing = true;
        known.shared.sound.retire();
        self.link.stop(window, false);
        self.link.stop(window, true);
        self.link.forget_layer(window);
        known.shared.capture.borrow_mut().take();
        known.shared.layer.borrow_mut().take();
        let browsers = self.browsers_of(window);
        if browsers.is_empty() {
            self.windows.remove(&window);
        }
        self.report_soon();
        browsers
    }

    fn close_page(&mut self, page: i64) -> Option<Browser> {
        let known = self.pages.get_mut(&page)?;
        known.closing = true;
        known.browser.clone()
    }

    pub(crate) fn title(&mut self, browser: i64, title: String) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.title != title
        {
            tab.title = title;
            self.report_soon();
        }
    }

    pub(crate) fn address(&mut self, browser: i64, address: String) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.address != address
        {
            tab.address = address;
            self.report_soon();
        }
    }

    pub(crate) fn icon_named(&mut self, browser: i64, address: &str) -> bool {
        let Some(tab) = self.tabs.get_mut(&browser) else {
            return false;
        };
        if tab.icon == address {
            return false;
        }
        address.clone_into(&mut tab.icon);
        if address.is_empty() {
            self.link.send(&FromEngine::Icon {
                tab: browser,
                png: String::new(),
            });
        }
        !address.is_empty()
    }

    pub(crate) fn icon(&mut self, browser: i64, address: &str, png: &[u8]) {
        if self
            .tabs
            .get(&browser)
            .is_some_and(|tab| tab.icon == address)
        {
            if self.reports.pending {
                self.report();
            }
            let png = STANDARD.encode(png);
            self.link.send(&FromEngine::Icon {
                tab: browser,
                png: if png.len() <= MOST_ICON {
                    png
                } else {
                    String::new()
                },
            });
        }
    }

    fn reloads(&mut self, browser: i64, now: Instant) -> bool {
        let Some(tab) = self.tabs.get_mut(&browser) else {
            return false;
        };
        let again = tab
            .ended
            .is_none_or(|ended| now.duration_since(ended) >= RELOAD_WAIT);
        tab.ended = Some(now);
        again
    }

    pub(crate) fn dialog_opened(
        &mut self,
        browser: i64,
        dialog: Dialog,
        callback: JsdialogCallback,
    ) -> bool {
        let Some(tab) = self.tabs.get_mut(&browser) else {
            return false;
        };
        if tab.dialog.is_some() {
            return false;
        }
        tab.dialog = Some(callback);
        self.link.send(&FromEngine::Dialog {
            tab: browser,
            dialog,
        });
        true
    }

    pub(crate) fn take_dialog(&mut self, browser: i64) -> Option<JsdialogCallback> {
        let callback = self.tabs.get_mut(&browser)?.dialog.take()?;
        self.link.send(&FromEngine::DialogClosed { tab: browser });
        Some(callback)
    }

    pub(crate) fn loading(&mut self, browser: i64, loading: bool) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.loading != loading
        {
            tab.loading = loading;
            self.report_soon();
        }
    }

    pub(crate) fn navigation_started(&mut self, browser: i64) -> Option<bool> {
        let tab = self.tabs.get(&browser)?;
        let window = self.windows.get(&tab.window)?;
        let active = !window.closing && window.focus.active == Some(browser);
        self.report_soon();
        Some(active)
    }

    pub(crate) fn shape(&mut self, browser: i64, shape: &str) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.shape != shape
        {
            shape.clone_into(&mut tab.shape);
            self.link.send(&FromEngine::Shape {
                tab: browser,
                shape: shape.to_owned(),
            });
        }
    }

    pub(crate) fn context(&self, browser: i64, selection: String, link: Option<String>) {
        if self.tabs.contains_key(&browser) {
            self.link.send(&FromEngine::Context {
                tab: browser,
                selection,
                link,
            });
        }
    }

    pub(crate) fn page_said(&mut self, browser: i64, frame: String, said: &str) {
        if !self.tabs.contains_key(&browser) {
            return;
        }
        let Ok(said) = serde_json::from_str::<renderer::Said>(said) else {
            return;
        };
        let report = match said {
            renderer::Said::Menu { menu, items } => FromEngine::Menu {
                tab: browser,
                frame: self.frame_handle(browser, frame),
                menu,
                items: items
                    .into_iter()
                    .map(|item| MenuItem {
                        label: item.label,
                        enabled: item.enabled,
                        chosen: item.chosen,
                    })
                    .collect(),
            },
            renderer::Said::Copied { text } => FromEngine::Copied { tab: browser, text },
        };
        self.link.send(&report);
    }

    fn frame_handle(&mut self, browser: i64, frame: String) -> i64 {
        if let Some(handle) = self.frame_handles.get(&(browser, frame.clone())) {
            return *handle;
        }
        let handle = self.next_frame;
        self.next_frame += 1;
        self.frame_handles.insert((browser, frame.clone()), handle);
        self.frames.insert(handle, (browser, frame));
        handle
    }
}

struct Closed {
    show: Option<i64>,
    end: bool,
}

fn run(command: ToEngine) {
    match command {
        ToEngine::OpenWindow {
            window,
            address,
            size,
        } => open_window(window, &address, size),
        ToEngine::Resize { window, size } => resize(window, size),
        ToEngine::Listen {
            window,
            selection,
            stream,
        } => {
            with(|engine| {
                if let Some(known) = engine.windows.get(&window)
                    && !known.closing
                    && let Some(tab) = known.focus.active
                {
                    known
                        .shared
                        .sound
                        .listen(window, tab, selection, stream, &engine.link.sound);
                }
            });
        }
        ToEngine::Capture { .. }
        | ToEngine::Format { .. }
        | ToEngine::Stop { .. }
        | ToEngine::Keyframe { .. }
        | ToEngine::Recover { .. }
        | ToEngine::Held { .. }
        | ToEngine::Bitrate { .. }
        | ToEngine::Pace { .. } => capture(&command),
        ToEngine::Layer { window, tab } => layer(window, tab),
        ToEngine::Still { window } => still(window),
        ToEngine::Activate { tab } => activate(tab),
        ToEngine::NewTab {
            window,
            address,
            ask,
        } => new_tab(window, &address, ask),
        ToEngine::CloseTab { tab } => close(with(|engine| engine.browser_of(tab)).flatten()),
        ToEngine::Dialog { tab, accept, text } => answer_dialog(tab, accept, text.as_deref()),
        ToEngine::CloseWindow { window } => {
            for browser in with(|engine| engine.close_window(window)).unwrap_or_default() {
                close(Some(browser));
            }
        }
        ToEngine::Pick {
            tab,
            frame,
            menu,
            choice,
        } => pick(tab, frame, menu, choice),
        ToEngine::OpenPage {
            page,
            width,
            height,
        } => open_page(page, width, height),
        ToEngine::ResizePage {
            page,
            width,
            height,
        } => resize_page(page, width, height),
        ToEngine::ClosePage { page } => close(with(|engine| engine.close_page(page)).flatten()),
        ToEngine::Adblock { enabled, excluded } => filters::configure(enabled, excluded),
        ToEngine::Reload { tab } => {
            if let Some(browser) = with(|engine| engine.browser_of(tab)).flatten() {
                browser.reload();
            }
        }
        ToEngine::Quit => quit(),
    }
}

fn open_window(window: i64, address: &str, size: Size) {
    let shared = with(|engine| {
        if engine.quitting || engine.windows.contains_key(&window) {
            return None;
        }
        let shared = Shared::new(size);
        engine.windows.insert(
            window,
            Window {
                shared: shared.clone(),
                focus: Focus::default(),
                closing: false,
            },
        );
        Some(shared)
    })
    .flatten();
    if let Some(shared) = shared {
        open_tab(window, address, None, None, shared);
    }
}

fn resize(window: i64, size: Size) {
    let browsers = with(|engine| {
        let shared = engine.shared_of(window)?;
        let started = Instant::now();
        if shared.resize(size, started) {
            let mut task = SettleTaskBuilder::new(window, started);
            if post_delayed_task(ThreadId::UI, Some(&mut task), SETTLE_LIMIT_MS) == 0 {
                shared.finish_resize(started);
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(layer) = shared.layer.borrow().as_ref() {
            layer.resize(size);
        }
        Some(engine.browsers_of(window))
    })
    .flatten()
    .unwrap_or_default();
    for browser in browsers {
        if let Some(host) = browser.host() {
            host.notify_screen_info_changed();
            host.was_resized();
        }
    }
}

fn capture(command: &ToEngine) {
    let repaint_tab = with(|engine| match *command {
        ToEngine::Capture {
            window,
            tab,
            bitrate,
            format,
            pace,
        } => {
            let shared = engine.shared_of(window)?;
            let pictures = engine.link().pictures(window, tab, false)?;
            let settings = Settings {
                format,
                bitrate,
                pace,
            };
            let encoder = Encoder::new(settings, pictures);
            *shared.capture.borrow_mut() = Some(Capture { tab, encoder });
            engine.browser_of(tab)
        }
        ToEngine::Format { window, format } => {
            let shared = engine.shared_of(window)?;
            let mut capture = shared.capture.borrow_mut();
            let capture = capture.as_mut()?;
            capture.encoder.set_format(format);
            engine
                .browser_of(capture.tab)
                .filter(|_| !shared.waits_for_page())
        }
        ToEngine::Stop { window } => {
            engine.link().stop(window, false);
            engine.shared_of(window)?.capture.borrow_mut().take();
            None
        }
        ToEngine::Keyframe { window } => {
            let shared = engine.shared_of(window)?;
            let mut capture = shared.capture.borrow_mut();
            let capture = capture.as_mut()?;
            capture.encoder.want_key();
            engine
                .browser_of(capture.tab)
                .filter(|_| !shared.waits_for_page())
        }
        ToEngine::Recover { window, ref marks } => {
            let shared = engine.shared_of(window)?;
            let mut capture = shared.capture.borrow_mut();
            let capture = capture.as_mut()?;
            capture.encoder.recover(marks);
            engine
                .browser_of(capture.tab)
                .filter(|_| !shared.waits_for_page())
        }
        ToEngine::Held { window, ref marks } => {
            let shared = engine.shared_of(window)?;
            if let Some(capture) = shared.capture.borrow_mut().as_mut() {
                capture.encoder.held(marks);
            }
            None
        }
        ToEngine::Bitrate { window, bitrate } => {
            let shared = engine.shared_of(window)?;
            if let Some(capture) = shared.capture.borrow_mut().as_mut() {
                capture.encoder.set_bitrate(bitrate);
            }
            None
        }
        ToEngine::Pace { window, pace } => {
            let shared = engine.shared_of(window)?;
            if let Some(capture) = shared.capture.borrow_mut().as_mut() {
                capture.encoder.set_pace(pace);
            }
            None
        }
        _ => None,
    })
    .flatten();
    if let ToEngine::Capture { window, .. } | ToEngine::Stop { window } = *command {
        draw_rate(window);
    }
    if let Some(host) = repaint_tab.and_then(|browser| browser.host()) {
        host.invalidate(PaintElementType::VIEW);
    }
}

wrap_task! {
    struct StartupTaskBuilder {
        tab: i64,
    }

    impl Task {
        fn execute(&self) {
            let browser = with(|engine| {
                let tab = engine.tabs.get(&self.tab)?;
                let window = engine.windows.get(&tab.window)?;
                (window.focus.active == Some(self.tab) && !window.shared.seen()).then(|| tab.browser.clone())
            })
            .flatten();
            if let Some(host) = browser.and_then(|browser| browser.host()) {
                host.set_windowless_frame_rate(UNSEEN_FRAME_RATE);
            }
        }
    }
}

fn draw_rate(window: i64) {
    let Some((browser, seen)) = with(|engine| {
        let window = engine.windows.get(&window)?;
        Some((
            engine.browser_of(window.focus.active?)?,
            window.shared.seen(),
        ))
    })
    .flatten() else {
        return;
    };
    let rate = if seen {
        SEEN_FRAME_RATE
    } else {
        UNSEEN_FRAME_RATE
    };
    if let Some(host) = browser.host() {
        host.set_windowless_frame_rate(rate);
    }
}

fn layer(window: i64, tab: Option<i64>) {
    let repaint_tab = with(|engine| {
        engine.link().stop(window, true);
        let shared = engine.shared_of(window)?;
        let mut layer = shared.layer.borrow_mut();
        if layer.is_none() && tab.is_some() {
            match Layer::new(window, engine.link().clone()) {
                Ok(made) => *layer = Some(made),
                Err(problem) => {
                    engine.link().send(&FromEngine::NoLayer { window, problem });
                    return None;
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        if tab.is_none() {
            engine.link().forget_layer(window);
            layer.take();
            return None;
        }
        #[cfg(target_os = "macos")]
        layer.as_mut()?.select(tab);
        #[cfg(not(target_os = "macos"))]
        {
            layer.as_mut()?.tab = tab;
        }
        engine.browser_of(tab?)
    })
    .flatten();
    draw_rate(window);
    if let Some(host) = repaint_tab.and_then(|browser| browser.host()) {
        host.invalidate(PaintElementType::VIEW);
    }
}

#[cfg(target_os = "macos")]
fn still(window: i64) {
    with(|engine| {
        let shared = engine.shared_of(window)?;
        shared.layer.borrow_mut().as_mut()?.want_still();
        Some(())
    });
}

#[cfg(not(target_os = "macos"))]
fn still(_window: i64) {}

fn activate(tab: i64) {
    let change = with(|engine| {
        let window = engine.tabs.get(&tab)?.window;
        let known = engine.windows.get_mut(&window)?;
        let change = known.focus.select(tab);
        if change.show.is_some() {
            known.shared.sound.retire();
            // Selection controls both input routing and the next capture.
            engine.report();
        }
        Some(change)
    });
    if let Some(change) = change.flatten() {
        change.apply();
    }
}

fn new_tab(window: i64, address: &str, ask: Option<i64>) {
    let shared = with(|engine| {
        let known = engine
            .windows
            .get_mut(&window)
            .filter(|known| !known.closing)?;
        Some((known.shared.clone(), known.focus.request()))
    })
    .flatten();
    if let Some((shared, focus)) = shared {
        open_tab(window, address, ask, Some(focus), shared);
    }
}

fn answer_dialog(tab: i64, accept: bool, text: Option<&str>) {
    if let Some(callback) = with(|engine| engine.take_dialog(tab)).flatten() {
        callback.cont(
            c_int::from(accept),
            Some(&CefString::from(text.unwrap_or_default())),
        );
    }
}

fn pick(tab: i64, frame: i64, menu: u32, choice: Option<u32>) {
    let target = with(|engine| {
        let (owner, frame) = engine.frames.get(&frame)?.clone();
        (owner == tab).then_some(())?;
        Some((engine.browser_of(tab)?, frame))
    })
    .flatten();
    if let Some((browser, frame)) = target {
        renderer::pick(&browser, &frame, menu, choice);
    }
}

fn quit() {
    let browsers = with(|engine| {
        engine.quitting = true;
        engine
            .tabs
            .values()
            .map(|tab| tab.browser.clone())
            .chain(
                engine
                    .pages
                    .values()
                    .filter_map(|page| page.browser.clone()),
            )
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if browsers.is_empty() {
        quit_message_loop();
        return;
    }
    let mut end = EndTaskBuilder::new();
    post_delayed_task(ThreadId::UI, Some(&mut end), QUIT_LIMIT_MS);
    for browser in browsers {
        close(Some(browser));
    }
}

fn open_tab(window: i64, address: &str, ask: Option<i64>, focus: Option<u64>, shared: Rc<Shared>) {
    let origin = Origin::Tab {
        window,
        opener: None,
        ask,
        focus,
    };
    create_tab(origin, shared, &CefString::from(address));
}

pub(crate) fn create_tab(origin: Origin, shared: Rc<Shared>, address: &CefString) -> c_int {
    let mut client = client::new(origin, shared);
    browser_host_create_browser(
        Some(&window_info()),
        Some(&mut client),
        Some(address),
        Some(&browser_settings()),
        None,
        None,
    )
}

fn page_size(width: u32, height: u32) -> Size {
    Size {
        width,
        height,
        scale: PAGE_SCALE,
    }
}

fn open_page(page: i64, width: u32, height: u32) {
    let shared = Shared::new(page_size(width, height));
    let context = with(|engine| {
        if engine.quitting {
            return None;
        }
        engine.pages.insert(
            page,
            Page {
                browser: None,
                observer: None,
                shared: shared.clone(),
                closing: false,
            },
        );
        if engine.page_context.is_none() {
            engine.page_context =
                request_context_create_context(Some(&RequestContextSettings::default()), None);
        }
        engine.page_context.clone()
    })
    .flatten();
    let mut client = client::new(Origin::Page { page }, shared);
    let mut extra = dictionary_value_create();
    if let Some(extra) = extra.as_mut() {
        extra.set_bool(Some(&CefString::from(renderer::HOST_PAGE)), 1);
    }
    let started = context.is_some_and(|mut context| {
        browser_host_create_browser(
            Some(&window_info()),
            Some(&mut client),
            Some(&CefString::from("about:blank")),
            Some(&browser_settings()),
            extra.as_mut(),
            Some(&mut context),
        ) == 1
    });
    if !started {
        with(|engine| engine.pages.remove(&page));
    }
}

fn resize_page(page: i64, width: u32, height: u32) {
    let browser = with(|engine| {
        let page = engine.pages.get(&page)?;
        page.shared.size.set(page_size(width, height));
        page.browser.clone()
    })
    .flatten();
    if let Some(host) = browser.and_then(|browser| browser.host()) {
        host.was_resized();
    }
}

pub(crate) fn window_info() -> WindowInfo {
    WindowInfo {
        windowless_rendering_enabled: 1,
        shared_texture_enabled: c_int::from(cfg!(target_os = "macos")),
        ..Default::default()
    }
}

pub(crate) fn browser_settings() -> BrowserSettings {
    BrowserSettings {
        windowless_frame_rate: SEEN_FRAME_RATE,
        background_color: OPAQUE_WHITE,
        ..Default::default()
    }
}

fn close(browser: Option<Browser>) {
    if let Some(host) = browser.and_then(|browser| browser.host()) {
        host.close_browser(1);
    }
}

pub(crate) fn after_created(browser: &mut Browser, origin: Origin) {
    let Some(message) = with(|engine| engine.created(browser, origin)) else {
        return;
    };
    let Some((message, change)) = message else {
        close(Some(browser.clone()));
        return;
    };
    let id = i64::from(browser.identifier());
    if matches!(origin, Origin::Tab { .. }) {
        change.apply();
    }
    let Some(host) = browser.host() else {
        return;
    };
    let mut observer = client::target_observer();
    let registration = host.add_dev_tools_message_observer(Some(&mut observer));
    with(|engine| engine.observing(id, registration));
    host.execute_dev_tools_method(message, Some(&"Target.getTargetInfo".into()), None);
}

pub(crate) fn page_process_ended(browser: &Browser) {
    let id = i64::from(browser.identifier());
    if with(|engine| engine.reloads(id, Instant::now())).unwrap_or(false) {
        browser.reload();
    }
}

pub(crate) fn before_close(browser: &Browser) {
    let id = i64::from(browser.identifier());
    let Some(closed) = with(|engine| engine.closed(id)) else {
        return;
    };
    if let Some(tab) = closed.show {
        show_tab(tab);
    }
    if closed.end {
        quit_message_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Focus, Instant, REPORT_INTERVAL, Reports, Size, drawn_at};

    #[test]
    fn a_late_timeout_cannot_retire_a_new_resize_even_at_the_same_size() {
        let size = Size {
            width: 800,
            height: 600,
            scale: 1.0,
        };
        let large = Size {
            width: 1280,
            height: 720,
            scale: 1.0,
        };
        let shared = super::Shared::new(large);
        let now = Instant::now();
        assert!(shared.resize(size, now));
        assert!(shared.waits_for_page());
        assert!(!shared.takes(1, 1280, 720, super::Painting::Memory));
        assert!(!shared.takes(1, 800, 600, super::Painting::Memory));
        assert!(shared.resize(large, now + Duration::from_millis(1)));
        let last = now + Duration::from_millis(2);
        assert!(shared.resize(size, last));
        assert!(!shared.resize(size, last + Duration::from_millis(1)));
        assert!(!shared.finish_resize(now));
        assert!(shared.waits_for_page());
        assert!(shared.finish_resize(last));
        assert!(!shared.waits_for_page());
        assert!(!shared.finish_resize(last));
    }

    #[test]
    fn a_software_preview_only_counts_for_its_own_tab() {
        use super::{Painting, Phase, Settling};
        let mut resize = Settling {
            started: Instant::now(),
            phase: Phase::Waiting,
        };
        #[cfg(target_os = "macos")]
        assert!(resize.next(1, Painting::Surface) == Phase::Drawn);
        resize.phase = resize.next(1, Painting::Memory);
        assert!(resize.phase == Phase::Preview(1));
        assert!(resize.next(2, Painting::Memory) == Phase::Preview(2));
        assert!(resize.next(1, Painting::Memory) == Phase::Drawn);
    }

    #[test]
    fn fractional_scales_round_like_chromiums_viewport() {
        for (width, height, scale, pixels, lines) in [
            (1000, 680, 1.1, 1100, 748),
            (800, 600, 1.2, 961, 720),
            (1020, 660, 4.0 / 3.0, 1360, 880),
            (881, 557, 1.5, 1322, 836),
            (1022, 674, 1.25, 1278, 843),
        ] {
            let size = Size {
                width,
                height,
                scale,
            };
            assert!(drawn_at(size, pixels, lines), "{size:?}");
            assert!(!drawn_at(size, pixels + 1, lines));
            assert!(!drawn_at(size, pixels, lines - 1));
        }
    }

    #[test]
    fn late_tabs_and_background_popups_cannot_take_focus_from_a_newer_choice() {
        let mut focus = Focus::default();
        use super::TabChange;
        let hide = |id| TabChange {
            hide: Some(id),
            show: None,
        };
        assert_eq!(
            focus.created(1, None),
            TabChange {
                hide: None,
                show: Some(1)
            }
        );
        let early = focus.request();
        let latest = focus.request();
        assert_eq!(focus.created(2, None), hide(2));
        assert_eq!(focus.created(3, Some(early)), hide(3));
        assert_eq!(focus.active, Some(1));
        assert_eq!(
            focus.created(4, Some(latest)),
            TabChange {
                hide: Some(1),
                show: Some(4)
            }
        );
        assert_eq!(focus.active, Some(4));
        let late = focus.request();
        assert_eq!(
            focus.select(1),
            TabChange {
                hide: Some(4),
                show: Some(1)
            }
        );
        assert_eq!(focus.created(5, Some(late)), hide(5));
        assert_eq!(focus.active, Some(1));
        let pending = focus.request();
        assert_eq!(focus.select(1), TabChange::default());
        assert_eq!(focus.created(6, Some(pending)), hide(6));
        assert_eq!(focus.active, Some(1));
    }

    #[test]
    fn isolated_changes_are_immediate_and_bursts_share_one_pending_report() {
        let now = Instant::now();
        let mut reports = Reports::default();
        assert_eq!(reports.request(now), Some(Duration::ZERO));
        assert_eq!(reports.request(now), None);
        assert_eq!(reports.wake(now), Some(Duration::ZERO));
        reports.sent(now);
        let elapsed = Duration::from_millis(5);
        assert_eq!(
            reports.request(now + elapsed),
            Some(REPORT_INTERVAL - elapsed)
        );
        // Switching tabs flushes early. The existing task must not replay
        // the snapshot and a further change must respect the new deadline.
        reports.sent(now + elapsed);
        assert!(!reports.pending);
        assert_eq!(reports.request(now + 2 * elapsed), None);
        let scheduled = now + REPORT_INTERVAL;
        assert_eq!(reports.wake(scheduled), Some(elapsed));
        assert_eq!(reports.request(scheduled), Some(elapsed));
        assert_eq!(reports.wake(scheduled + elapsed), Some(Duration::ZERO));
        reports.sent(scheduled + elapsed);
        assert_eq!(
            reports.request(now + 3 * REPORT_INTERVAL),
            Some(Duration::ZERO)
        );
        reports.sent(now + 3 * REPORT_INTERVAL);
        assert_eq!(reports.wake(now + 3 * REPORT_INTERVAL), None);
    }
}
