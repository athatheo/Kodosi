//! What `kodosi show` puts on the canvas, and what it answers.

use std::path::PathBuf;

use super::{
    files::{self, Files, Showing},
    task::Task,
};
use crate::{
    canvas::CanvasAnswer,
    pipe::{BROWSER_PIPE, SCREEN_PIPE},
    shared_screen::ScreenShown,
    text::Text,
};

const MOST_LISTED_OTHERS: usize = 6;

pub(crate) struct Show {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) address: Option<String>,
    pub(crate) browser_as_it_is: bool,
    pub(crate) screen: Option<ScreenShown>,
    pub(crate) folder: PathBuf,
    pub(crate) session: String,
    pub(crate) agent: Option<String>,
}

pub(crate) struct ShowResult {
    pub(crate) answer: CanvasAnswer,
    pub(crate) files: Vec<(String, String)>,
}

/// What is on the canvas now, and the addresses that its browser still has to open.
pub(super) struct Shown {
    pub(super) lines: Vec<String>,
    pub(super) files: Vec<(String, String)>,
    pub(super) addresses: Vec<String>,
}

impl Task {
    pub(super) async fn show(&mut self, show: Show) -> Result<Shown, Text> {
        let Show {
            paths,
            address,
            browser_as_it_is,
            screen,
            session,
            ..
        } = show;
        let without_browser = self.without_browser();
        if (address.is_some() || browser_as_it_is)
            && let Some(missing) = without_browser
        {
            return Err(missing);
        }
        let screen_line = match screen {
            Some(screen) => {
                let line = shown_screen(&screen, &session);
                self.show_screen(screen).await?;
                Some(line)
            }
            None => None,
        };
        let can_browse = without_browser.is_none();
        let (pages, kept): (Vec<_>, Vec<_>) = files::examine_all(paths)
            .await?
            .into_iter()
            .partition(|file| can_browse && file.loads.is_some() && file.address().is_some());
        let showing = self.files.show(kept).await;
        let mut lines = shown(&showing, &session);
        lines.extend(also_on_canvas(&showing, &self.files));
        let screen = screen_line.is_some();
        lines.extend(screen_line);
        let mut addresses = Vec::from_iter(address);
        for page in pages {
            lines.push(format!(
                "{} loads {} from the network. It opens in the canvas browser.",
                page.name(),
                page.loads.as_deref().unwrap_or_default()
            ));
            addresses.extend(page.address());
        }
        let browser = browser_as_it_is || !addresses.is_empty();
        if browser {
            let shows = self.browser().pages.in_front();
            if addresses.is_empty() {
                let at = shows.map_or_default(|address| format!(" at {address}"));
                lines.insert(0, format!("The canvas of {session} shows its browser{at}."));
            }
        }
        let front = if browser {
            Some(BROWSER_PIPE.to_owned())
        } else if screen {
            Some(SCREEN_PIPE.to_owned())
        } else {
            showing.shown.first().map(|shown| shown.key.clone())
        };
        if let Some(key) = front {
            self.open = Some(self.mark(key));
        }
        self.publish();
        let files = showing
            .shown
            .into_iter()
            .filter(|file| self.files.contains(&file.key))
            .map(|file| (file.key, file.name))
            .collect();
        Ok(Shown {
            lines,
            files,
            addresses,
        })
    }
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
        lines.push(format!("The canvas of {session} shows {names}."));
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
            crate::canvas::MOST_ITEMS,
            showing.dropped.join(", ")
        ));
    }
    lines
}

fn also_on_canvas(showing: &Showing, files: &Files) -> Option<String> {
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
