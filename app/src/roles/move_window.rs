//! The move-window role: moves another program's window to a virtual desktop and ends. The shell starts it for each
//! window dragged in Spread, so that a crash in Windows' undocumented interface never reaches the shell.

use std::process::ExitCode;

use mochi_windows::desktops;
use mochi_windows::toplevel::WindowId;

pub fn run(window: isize, desktop: &str) -> crate::Result {
    desktops::move_window(WindowId::from_raw(window), desktop)?;
    Ok(ExitCode::SUCCESS)
}
