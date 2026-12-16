#[cfg(all(target_os = "linux", feature = "host"))]
mod desktop;
pub mod link;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod live;
#[cfg(feature = "host")]
mod wire;

#[cfg(all(target_os = "linux", feature = "host"))]
pub use desktop::{Desktop, Screen, WindowLogin};
#[cfg(feature = "host")]
pub use host::{Binding, Catalog, Error, Listing, Pipe, Screens, Settings};
pub use link::Notice;
#[cfg(feature = "host")]
pub use live::Wanted;
pub use stream::viewer::Viewer;
