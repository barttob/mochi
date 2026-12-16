//! Every Windows system call Mochi makes, wrapped in safe functions; no other crate may use unsafe code.

pub mod composition;
pub mod elevation;
pub mod keyboard;
pub mod process;
pub mod system;
pub mod taskbar;
pub mod thumbnails;
pub mod toplevel;
pub mod window;

pub use windows::core::{Error, Result};
