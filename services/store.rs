//! Where services keep what must outlive a run (reminders, clipboard pins), and writing it without tearing.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `%LOCALAPPDATA%\MochiShell`, created if missing (`%LOCALAPPDATA%\Mochi` belongs to another app).
pub fn state_dir() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))?;
    let dir = PathBuf::from(base).join("MochiShell");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Writes `bytes` to a temporary file beside `path`, then moves it over `path`, so a crash never leaves half a file.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".new");
    let temporary = PathBuf::from(temporary);
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_whole_files() {
        let dir = std::env::temp_dir().join(format!("mochi-store-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("reminders.txt");
        write_atomically(&path, b"first").unwrap();
        write_atomically(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert!(!dir.join("reminders.txt.new").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
