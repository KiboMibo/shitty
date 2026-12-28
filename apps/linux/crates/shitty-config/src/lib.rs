//! Configuration, theme, bookmark, SSH and quick-frame parity for the Linux
//! iced app. Every module ports a named C++ source; the cited file is the
//! authority for semantics.

pub mod atomic;
pub mod bookmarks;
pub mod probe;
pub mod quick;
pub mod schema;
pub mod schemes;
pub mod ssh;
pub mod store;

pub use bookmarks::{Bookmark, BookmarkShelf, FolderIcon, FolderStyle};
pub use quick::{QuickDim, QuickFrame, QuickGeometry};
pub use schema::{
    AppEntry, BackgroundBlur, Color, EnvEntry, Osc52Select, ShittyConfig, SymbolFont, TabBar,
    TitleFallback, DEFAULT_URI_SCHEMES,
};
pub use schemes::ColorScheme;
pub use ssh::{SshHost, TeleportHost};
pub use store::{ConfigError, ConfigStore, SaveError};
