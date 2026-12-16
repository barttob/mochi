//! Where Mochi keeps its files: %LOCALAPPDATA%\MochiShell (another app already uses %LOCALAPPDATA%\Mochi).

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::SystemTime;

fn dir() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))?;
    let dir = PathBuf::from(base).join("MochiShell");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// mochi.toml in %APPDATA%\MochiShell (roaming, as settings are); the folder is created, the file is not.
pub fn config() -> io::Result<PathBuf> {
    let base =
        std::env::var_os("APPDATA").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not set"))?;
    let dir = PathBuf::from(base).join("MochiShell");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("mochi.toml"))
}

/// The taskbar state saved before hiding it; present only while Mochi has the taskbar hidden.
pub fn taskbar_state() -> io::Result<PathBuf> {
    Ok(dir()?.join("taskbar.state"))
}

/// Appends one line to bounce.log, which records every restore Bounce performs.
pub fn log_bounce(line: &str) {
    let write = || -> io::Result<()> {
        let mut log = fs::OpenOptions::new().create(true).append(true).open(dir()?.join("bounce.log"))?;
        let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        writeln!(log, "{secs} {line}")
    };
    // Bounce has no console; a log it cannot write must not stop it restoring the taskbar.
    let _ = write();
}
