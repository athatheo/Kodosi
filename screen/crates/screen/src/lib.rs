#[cfg(all(target_os = "linux", feature = "host"))]
mod desktop;
#[cfg(target_os = "macos")]
pub mod handover;
pub mod link;
#[cfg(target_os = "macos")]
pub mod signature;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod live;
#[cfg(feature = "host")]
mod wire;

#[cfg(all(target_os = "linux", feature = "host"))]
pub use desktop::{Desktop, Screen};
#[cfg(feature = "host")]
pub use host::{Error, Pipe, Screens, Settings};
pub use link::{Notice, Question};
#[cfg(feature = "host")]
pub use live::Wanted;
pub use stream::viewer::Viewer;
