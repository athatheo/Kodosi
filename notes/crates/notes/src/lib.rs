//! One person's notebook: the pages they keep, plus a page for each day. This crate defines what a
//! page is, how two copies of it merge, and how one device stores the notebook and syncs it with
//! the person's other devices. Its only I/O is one folder; it knows nothing about networking or
//! the apps.

mod body;
mod book;
mod contract;
mod date;
mod diff;
mod ink;
mod merge;
mod notes;
mod store;

pub use body::Body;
pub use book::{Kind, PageEntry};
pub use contract::{CONTRACT, LeafState, ToNotes, ToView};
pub use ink::{Ink, Stroke};
pub use notes::{Frame, MOST_UNIT_BYTES, Notes, Push, plain};
