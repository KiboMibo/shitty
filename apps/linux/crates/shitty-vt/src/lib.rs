//! Safe VT core, terminal snapshots, PTY sessions and process inspection
//! over the `shitty-vt-sys` C facade.

pub use shitty_vt_sys as ffi;

mod core;
mod process_info;
mod pty;
mod snapshot;

pub use core::*;
pub use process_info::*;
pub use pty::*;
pub use snapshot::*;
