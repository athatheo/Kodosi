//! The shared browser of a canvas, as the canvas's task holds it.

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Duration};

use shared_browser::{Place, State, Window, WindowEnd, link::Pages};
use tokio::{
    sync::{Mutex, watch},
    time::Instant,
};
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::{
    browser_agent::{self, History},
    cut, files,
    handle::Reply,
    measure::Page,
    profiles,
    task::Task,
};
use crate::{
    canvas::{
        BrowserAction, BrowserHighlight, BrowserState, BrowserTab, CanvasBrowser, MOST_ID,
        MOST_TABS, MOST_TITLE, MOST_URL, opens,
    },
    pipe::{BROWSER_PIPE, Viewed},
    text::Text,
};

const HIGHLIGHT_WATCHED_LIMIT: Duration = Duration::from_secs(30);
const HIGHLIGHT_MAX_LIMIT: Duration = Duration::from_mins(1);
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(150);
const MOST_KEPT_ADDRESS: usize = 4096;
const MOST_PROBLEM_SHOWN: usize = 300;
const FIRST_PAGE: &str = "about:blank";

#[derive(Default)]
pub(super) struct Browser {
    id: Uuid,
    /// The pages that the browser opens again.
    pub(super) pages: Pages,
    pub(super) listed: CanvasBrowser,
    /// Agents use the browser one after the other.
    turns: Arc<Mutex<History>>,
    window: Option<Shown>,
    /// Who waits for the window that opens now.
    opening: Option<Vec<Reply<Opened>>>,
    size: (u32, u32),
    marked: Option<Marked>,
    delivered: HashSet<String>,
    closed: CancellationToken,
}

struct Shown {
    window: Window,
    /// Whether it was opened for a shared session, which has no kept sign-ins.
    shared: bool,
    state: watch::Receiver<State>,
    used: watch::Receiver<Option<std::time::Instant>>,
}

/// The element that a highlight marks.
pub(super) struct Marked {
    pub(super) folder: PathBuf,
    pub(super) target: String,
    pub(super) page: Option<String>,
    pub(super) measuring: Option<DropGuard>,
}

/// An open window, and what says that its browser went off the canvas.
pub(super) struct Opened {
    pub(super) window: Window,
    pub(super) closed: CancellationToken,
}

pub(super) enum News {
    Changed,
    Used,
    Ended(WindowEnd),
}

/// What of a browser goes when its window closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Forget {
    Nothing,
    Pages,
    Everything,
}

pub(super) fn closed() -> Text {
    text!("The canvas browser is closed.")
}

pub(super) fn stopped() -> Text {
    text!("The browser stopped. Try again.")
}

pub(super) async fn news(browser: &mut Option<Browser>) -> News {
    let Some(shown) = browser.as_mut().and_then(|browser| browser.window.as_mut()) else {
        return std::future::pending().await;
    };
    tokio::select! {
        biased;
        end = shown.window.closed() => News::Ended(end),
        Ok(()) = shown.state.changed() => News::Changed,
        Ok(()) = shown.used.changed() => News::Used,
    }
}

impl Browser {
    pub(super) const fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    pub(super) fn listed(&self, getting: Option<u8>) -> CanvasBrowser {
        CanvasBrowser {
            getting: getting.filter(|_| self.is_opening()),
            ..self.listed.clone()
        }
    }

    /// Takes over what the window shows. Says whether its mark has to be measured again.
    fn follow(&mut self) -> bool {
        let Some(shown) = &mut self.window else {
            return false;
        };
        let state = shown.state.borrow_and_update();
        let tabs: Vec<_> = state
            .tabs
            .iter()
            .take(MOST_TABS)
            .map(|tab| BrowserTab {
                id: cut(&tab.id, MOST_ID),
                title: cut(&tab.title, MOST_TITLE),
                url: cut(&tab.address, MOST_URL),
                active: tab.active,
            })
            .collect();
        if let Some(pages) = kept_pages(&state.tabs) {
            self.pages = pages;
        }
        let size = (state.width, state.height);
        drop(state);
        let page = active_page(&tabs);
        let marked = self.marked.as_ref().and_then(|mark| mark.page.as_deref());
        if active_page(&self.listed.tabs) != page && (marked.is_none() || marked != page) {
            self.clear_highlight();
        }
        self.listed.state = BrowserState::Awake;
        self.listed.tabs = tabs;
        self.listed.problem = None;
        std::mem::replace(&mut self.size, size) != size && self.listed.highlight.is_some()
    }

    /// The files that came down since the last look.
    fn downloads(&mut self) -> Vec<PathBuf> {
        let Some(shown) = &self.window else {
            return Vec::new();
        };
        let state = shown.state.borrow();
        self.delivered
            .retain(|id| state.downloads.iter().any(|file| &file.id == id));
        let done = state.downloads.iter().filter(|file| file.done);
        done.filter(|file| self.delivered.insert(file.id.clone()))
            .map(|file| PathBuf::from(&file.path))
            .collect()
    }

    pub(super) fn clear_highlight(&mut self) {
        self.marked = None;
        self.listed.highlight = None;
    }

    /// Shows why the browser does not work, until its window has news.
    pub(super) fn fail(&mut self, problem: &Text) {
        let english = problem.to_string();
        let shown = match english.char_indices().nth(MOST_PROBLEM_SHOWN) {
            Some((end, _)) => Text::plain(english[..end].to_owned()),
            None => problem.clone(),
        };
        self.rest(BrowserState::Asleep, Some(shown));
    }

    fn rest(&mut self, state: BrowserState, problem: Option<Text>) {
        self.clear_highlight();
        self.listed.state = state;
        self.listed.doing = None;
        self.listed.problem = problem;
    }
}

impl Task {
    /// Why there can be no browser, when there is none yet.
    pub(super) fn without_browser(&self) -> Option<Text> {
        browser_agent::missing(&self.services.agent_browser).filter(|_| self.browser.is_none())
    }

    /// The browser of this canvas, which comes with its first use.
    pub(super) fn browser(&mut self) -> &mut Browser {
        self.browser.get_or_insert_with(|| Browser {
            id: Uuid::now_v7(),
            listed: CanvasBrowser {
                changed: self.files.stamp.next(),
                own_sign_ins: *self.shared.borrow(),
                ..CanvasBrowser::default()
            },
            ..Browser::default()
        })
    }

    /// Lets an agent use the browser. `shown` marks the browser as what changed last here.
    pub(super) fn use_browser(&mut self, shown: bool) -> Result<(Uuid, Arc<Mutex<History>>), Text> {
        if let Some(missing) = self.without_browser() {
            return Err(missing);
        }
        let browser = self.browser();
        let turns = (browser.id, Arc::clone(&browser.turns));
        if shown {
            self.change = Some(self.mark(BROWSER_PIPE.to_owned()));
        }
        self.publish();
        Ok(turns)
    }

    pub(super) fn shown_window(&self) -> Result<Window, Text> {
        let shown = self
            .browser
            .as_ref()
            .and_then(|browser| browser.window.as_ref());
        shown.map(|shown| shown.window.clone()).ok_or_else(closed)
    }

    pub(super) fn window(&mut self, of: Option<Uuid>, uses: bool, reply: Reply<Opened>) {
        if of.is_none() && uses {
            self.browser();
        }
        self.keep_sign_ins_apart();
        let browser = self.browser.as_mut();
        let Some(browser) = browser.filter(|own| of.is_none_or(|id| id == own.id)) else {
            drop(reply.send(Err(closed())));
            return;
        };
        if let Some(waiting) = &mut browser.opening {
            waiting.push(reply);
            return;
        }
        let problem = browser.listed.problem.clone();
        let answer = match (&browser.window, &problem) {
            (_, Some(problem)) if !uses => Err(problem.clone()),
            (Some(shown), _) => match shown.window.end_reason() {
                None => Ok(Opened {
                    window: shown.window.clone(),
                    closed: browser.closed.clone(),
                }),
                Some(WindowEnd::LastTab) => Err(closed()),
                // The window can end before this task hears of it.
                Some(WindowEnd::Disconnected) if !uses => Err(stopped()),
                Some(_) => return self.open_window(vec![reply]),
            },
            (None, _) => return self.open_window(vec![reply]),
        };
        if problem.is_some() && answer.is_ok() {
            browser.follow();
        }
        drop(reply.send(answer));
        self.publish();
    }

    fn open_window(&mut self, waiting: Vec<Reply<Opened>>) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        browser.window = None;
        browser.opening = Some(waiting);
        browser.listed.state = BrowserState::Starting;
        browser.listed.problem = None;
        let (id, closed) = (browser.id, browser.closed.clone());
        let mut pages = browser.pages.clone();
        if pages.addresses.is_empty() {
            pages.addresses.push(FIRST_PAGE.to_owned());
        }
        let (host, leaving) = (Arc::clone(&self.services.browsers), self.leaving.clone());
        let (shared, folder) = (self.shared.clone(), self.folder.clone());
        let window = self.id.to_string();
        let opening = async move {
            // The next window has the same name, profile and sockets of agent-browser.
            if let Some(leaving) = leaving {
                leaving.cancelled().await;
            }
            let browsers = host.browsers().await?;
            let shared = *shared.borrow();
            let place = Place {
                profile: if shared { &window } else { profiles::KEPT }.to_owned(),
                window,
                pages,
                folder: folder.borrow().clone(),
                shared,
            };
            let window = browsers.open(place).await;
            window
                .map(|window| (window, shared))
                .map_err(|problem| Text::plain(problem.to_string()))
        };
        let opening = async move { closed.run_until_cancelled(opening).await };
        self.jobs.start(opening, move |canvas: &mut Self, opened| {
            if let Some(opened) = opened {
                canvas.window_opened(id, opened);
            }
        });
        self.publish();
    }

    fn window_opened(&mut self, id: Uuid, opened: Result<(Window, bool), Text>) {
        let shared = *self.shared.borrow();
        let Some(browser) = self.browser.as_mut().filter(|browser| browser.id == id) else {
            return self.close_window(opened.ok().map(|(window, _)| window), Forget::Nothing);
        };
        let waiting = browser.opening.take().unwrap_or_default();
        match opened {
            // Who may see it changed meanwhile, and with that the sign-ins that it may have.
            Ok((window, of)) if of != shared => {
                self.close_window(Some(window), Forget::Nothing);
                return self.open_window(waiting);
            }
            Ok((window, _)) => {
                let (mut state, mut used) = (window.state(), window.used());
                state.mark_changed();
                used.mark_unchanged();
                for reply in waiting {
                    drop(reply.send(Ok(Opened {
                        window: window.clone(),
                        closed: browser.closed.clone(),
                    })));
                }
                browser.window = Some(Shown {
                    window,
                    shared,
                    state,
                    used,
                });
            }
            Err(problem) => {
                browser.fail(&problem);
                for reply in waiting {
                    drop(reply.send(Err(problem.clone())));
                }
            }
        }
        self.publish();
    }

    pub(super) async fn browser_news(&mut self, news: News) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        if matches!(news, News::Used) {
            browser.clear_highlight();
            return self.publish();
        }
        // The last tab can close in the same turn that a download finishes.
        let measure = browser.follow();
        for file in browser.downloads() {
            match files::examine_all(vec![file]).await {
                Ok(files) => drop(self.files.show(files).await),
                Err(problem) => tracing::debug!(%problem, "the canvas does not show this download"),
            }
        }
        if let News::Ended(end) = news {
            self.window_ended(end);
        } else if measure {
            self.measure_again();
        }
        self.publish();
    }

    fn window_ended(&mut self, end: WindowEnd) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        let ended = browser.window.take().map(|shown| shown.window);
        match end {
            WindowEnd::LastTab => {
                browser.closed.cancel();
                self.browser = None;
                self.close_window(ended, Forget::Pages);
            }
            WindowEnd::Restart => {
                browser.rest(BrowserState::Starting, None);
                self.open_window(Vec::new());
            }
            WindowEnd::Closed => browser.rest(BrowserState::Asleep, None),
            WindowEnd::Disconnected => browser.rest(BrowserState::Asleep, Some(stopped())),
        }
    }

    /// Closes a window with the kept sign-ins once the session is shared, and one without them once
    /// it is private again. A window that opens now is looked at when it comes.
    pub(super) fn keep_sign_ins_apart(&mut self) {
        let shared = *self.shared.borrow();
        let Some(browser) = &mut self.browser else {
            return;
        };
        browser.listed.own_sign_ins = shared;
        if let Some(other) = browser.window.take_if(|shown| shown.shared != shared) {
            browser.rest(BrowserState::Asleep, None);
            self.close_window(Some(other.window), Forget::Nothing);
        }
        self.publish();
    }

    /// Takes the browser off the canvas with the profile that a shared session gave it.
    pub(super) fn take_off_browser(&mut self) {
        if self.browser.is_some() {
            self.end_browser(true);
        }
    }

    pub(super) fn end_browser(&mut self, for_good: bool) {
        let browser = self.browser.take();
        if let Some(browser) = &browser {
            browser.closed.cancel();
        }
        let window = browser.and_then(|browser| browser.window);
        let forget = if for_good {
            Forget::Everything
        } else {
            Forget::Nothing
        };
        self.close_window(window.map(|shown| shown.window), forget);
    }

    /// Closes a window in its own time.
    fn close_window(&mut self, window: Option<Window>, forget: Forget) {
        let earlier = self.leaving.take();
        let gone = CancellationToken::new();
        self.leaving = Some(gone.clone());
        let (host, agent) = (Arc::clone(&self.services.browsers), Arc::clone(&self.agent));
        let name = self.id.to_string();
        let closing = async move {
            let _gone = gone.drop_guard();
            if let Some(earlier) = earlier {
                earlier.cancelled().await;
            }
            if let Some(window) = window {
                window.close().await;
                window.closed().await;
                host.forget_window(&name).await;
            }
            if forget == Forget::Everything
                && let Err(problem) = host.remove_profile(&name).await
            {
                tracing::warn!(%problem, "the profile of a closed session stays");
            }
            if forget != Forget::Nothing {
                agent.forget_pages().await;
            }
        };
        self.jobs.start(closing, |_: &mut Self, ()| {});
    }

    /// Changes what the canvas says of one browser, unless that went off the canvas.
    pub(super) fn change_browser(&mut self, id: Uuid, change: impl FnOnce(&mut Browser)) {
        if let Some(browser) = self.browser.as_mut().filter(|browser| browser.id == id) {
            change(browser);
            self.publish();
        }
    }

    pub(super) fn agent_did(&mut self, id: Uuid, action: Option<BrowserAction>) {
        let changed = self.files.stamp.next();
        self.change_browser(id, |browser| {
            browser.listed.doing = None;
            if let Some(action) = action {
                browser.listed.last = Some(action);
                browser.listed.changed = changed;
            }
        });
    }

    /// Marks an element for the people who look, and brings the browser to the front.
    pub(super) fn highlight(
        &mut self,
        id: Uuid,
        marked: Marked,
        (x, y, width, height): (u32, u32, u32, u32),
        action: BrowserAction,
    ) {
        let at = self.files.stamp.next();
        let browser = self.browser.as_mut().filter(|browser| browser.id == id);
        let Some((browser, watched)) = browser.and_then(|browser| {
            let watched = browser.window.as_ref()?.window.watched();
            Some((browser, watched))
        }) else {
            return;
        };
        browser.marked = Some(marked);
        browser.listed.highlight = Some(BrowserHighlight {
            agent: cut(&action.agent, MOST_ID),
            x,
            y,
            width,
            height,
            at,
        });
        self.open = Some(self.mark(BROWSER_PIPE.to_owned()));
        self.agent_did(id, Some(action));
        self.jobs
            .start(seen(watched), move |canvas: &mut Self, ()| {
                canvas.change_highlight(at, None);
            });
    }

    /// Moves the highlight of that time, or takes it away.
    fn change_highlight(&mut self, at: u64, area: Option<(u32, u32, u32, u32)>) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        let highlight = browser.listed.highlight.as_mut();
        let Some(highlight) = highlight.filter(|highlight| highlight.at == at) else {
            return;
        };
        match area {
            Some((x, y, width, height)) => {
                (highlight.x, highlight.y) = (x, y);
                (highlight.width, highlight.height) = (width, height);
            }
            None => browser.clear_highlight(),
        }
        self.publish();
    }

    /// Finds the marked element again after the window got another size.
    fn measure_again(&mut self) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        let (Some(marked), Some(highlight), Some(shown)) = (
            &mut browser.marked,
            &browser.listed.highlight,
            &browser.window,
        ) else {
            return;
        };
        let (at, target) = (highlight.at, marked.target.clone());
        let page = Page {
            agent: Arc::clone(&self.agent),
            window: shown.window.clone(),
            folder: marked.folder.clone(),
        };
        let measuring = CancellationToken::new();
        marked.measuring = Some(measuring.clone().drop_guard());
        let turns = Arc::clone(&browser.turns);
        let measure = async move {
            tokio::time::sleep(RESIZE_DEBOUNCE).await;
            let _turn = turns.lock().await;
            page.mark(&target).await
        };
        let measure = async move { measuring.run_until_cancelled(measure).await };
        self.jobs
            .start(measure, move |canvas: &mut Self, measured| {
                if let Some(measured) = measured {
                    let area = measured.ok().and_then(Result::ok).map(|(area, _)| area);
                    canvas.change_highlight(at, area);
                }
            });
    }
}

/// Ends when people saw a mark for a while, or when nobody came to see it.
async fn seen(mut watched: watch::Receiver<bool>) {
    let seen = async {
        drop(watched.wait_for(|watched| *watched).await);
        tokio::time::sleep(HIGHLIGHT_WATCHED_LIMIT).await;
    };
    let limit = Instant::now() + HIGHLIGHT_MAX_LIMIT;
    drop(tokio::time::timeout_at(limit, seen).await);
}

/// The pages of these tabs that can open again, if there are any.
fn kept_pages(tabs: &[shared_browser::Tab]) -> Option<Pages> {
    let mut pages = Pages::default();
    for tab in tabs.iter().take(MOST_TABS) {
        if tab.active {
            pages.front = pages.addresses.len();
        }
        if opens(&tab.address) && tab.address.len() <= MOST_KEPT_ADDRESS {
            pages.addresses.push(tab.address.clone());
        }
    }
    pages.front = pages.front.min(pages.addresses.len().checked_sub(1)?);
    Some(pages)
}

fn active_page(tabs: &[BrowserTab]) -> Option<&str> {
    let active = tabs.iter().find(|tab| tab.active);
    active.map(|tab| page_of(&tab.url))
}

pub(super) fn page_of(address: &str) -> &str {
    let address = &address[..address.floor_char_boundary(MOST_URL)];
    address.split('#').next().unwrap_or(address)
}

impl Viewed for shared_browser::Pipe {
    async fn send(&self, message: Vec<u8>) -> bool {
        Self::send(self, &message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        Self::receive(self).await.map(Into::into)
    }
}
