//! The canvas of a session of this computer: its files, its shared browser and its screen.

use super::Canvas;

mod attach;
mod browser;
mod browser_agent;
mod browser_command;
mod documents;
mod driving;
mod engine;
mod files;
mod handle;
mod measure;
mod page;
mod profiles;
mod render;
mod sheets;
mod show;
mod task;
#[cfg(test)]
mod tests;
mod viewers;

pub(crate) use browser_agent::close_left;
pub(crate) use browser_command::BrowserCommand;
pub(crate) use documents::DocumentAction;
pub(crate) use files::MOST_PAGE_SOURCE;
pub(crate) use handle::{CanvasHandle, CanvasServices, SavedCanvas};
pub(crate) use profiles::keep_profiles;
pub(crate) use show::Show;
pub(crate) use viewers::Viewers;

impl Canvas {
    fn is_empty(&self) -> bool {
        self.items.is_empty()
            && self.browser.is_none()
            && self.screen.is_none()
            && self.code.is_none()
    }
}

fn cut(text: &str, most: usize) -> String {
    text[..text.floor_char_boundary(most)].to_owned()
}
