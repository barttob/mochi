//! Every Windows system call Mochi makes, wrapped in safe functions; no other crate may use unsafe code.

pub mod appbar;
pub mod audio;
pub mod clipboard;
pub mod colours;
mod com;
pub mod composition;
pub mod crash;
pub mod crypto;
pub mod dragdrop;
pub mod elevation;
pub mod filewatch;
pub mod hotkey;
pub mod http;
pub mod keyboard;
pub mod locale;
pub mod media;
pub mod monitors;
pub mod paint;
pub mod pipe;
pub mod power;
pub mod process;
pub mod registry;
pub mod shell;
pub mod shortcut;
pub mod sysinfo;
pub mod system;
pub mod taskbar;
pub mod thumbnails;
pub mod toplevel;
pub mod volume;
pub mod window;

pub use windows::core::{Error, Result};
