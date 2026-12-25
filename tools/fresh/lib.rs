//! Mochi Fresh: signed updates installed only after a click, the per-user installer and uninstaller, and crash
//! reports kept on this PC until the user sends one.

pub mod backup;
pub mod crash;
mod hex;
pub mod identity;
pub mod install;
pub mod release;
pub mod update;

/// This build's version, as releases are numbered.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where releases and issues live.
pub const REPO: &str = "barttob/mochi";

/// A Windows process creation flag: the child gets no console and does not share this process's.
const DETACHED_PROCESS: u32 = 0x0000_0008;
