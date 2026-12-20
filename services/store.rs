//! Where services keep what must outlive a run (reminders, clipboard pins), and writing it without tearing.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use mochi_windows::clipboard;

/// `%LOCALAPPDATA%\MochiShell`, created if missing (`%LOCALAPPDATA%\Mochi` belongs to another app).
pub fn state_dir() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))?;
    let dir = PathBuf::from(base).join("MochiShell");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// A missing file can be created on the first change. If an existing file cannot be read, keep working in
/// memory but disarm writes for this run: the empty fallback must never replace the user's state.
pub(crate) fn load<T>(file: &mut Option<PathBuf>, read: impl FnOnce(&Path) -> io::Result<T>) -> Option<T> {
    let path = file.as_deref()?;
    match read(path) {
        Ok(value) => Some(value),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            eprintln!("mochi: cannot read {}: {error}; changes will not be saved", path.display());
            *file = None;
            None
        }
    }
}

/// A history encrypted for the Windows user. Cache its last successful encoding to avoid sealing unchanged data.
pub(crate) struct Encrypted {
    path: PathBuf,
    written: Vec<u8>,
}

impl Encrypted {
    pub(crate) fn open<T>(
        mut file: Option<PathBuf>,
        decode: fn(&[u8]) -> Option<Vec<T>>,
        empty: impl FnOnce() -> Vec<u8>,
    ) -> (Option<Self>, Vec<T>) {
        let loaded = load(&mut file, |path| {
            let bytes = clipboard::unprotect(&fs::read(path)?).map_err(io::Error::other)?;
            let entries = decode(&bytes).ok_or(io::ErrorKind::InvalidData)?;
            Ok((bytes, entries))
        });
        let Some(path) = file else { return (None, Vec::new()) };
        let (written, entries) = loaded.unwrap_or_else(|| (empty(), Vec::new()));
        (Some(Self { path, written }), entries)
    }

    pub(crate) fn save(&mut self, bytes: Vec<u8>) {
        if self.written == bytes {
            return;
        }
        let sealed = clipboard::protect(&bytes).map_err(io::Error::other);
        match sealed.and_then(|sealed| write_atomically(&self.path, &sealed)) {
            Ok(()) => self.written = bytes,
            Err(error) => eprintln!("mochi: cannot save {}: {error}", self.path.display()),
        }
    }
}

/// Writes `bytes` to a temporary file beside `path`, then moves it over `path`, so a crash never leaves half a file.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".new");
    let mut temporary = PathBuf::from(temporary);
    let mut file = loop {
        match fs::File::create_new(&temporary) {
            Ok(file) => break file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                // A concurrent writer or a previous crash may have left this name in use.
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                temporary.set_extension(format!("new-{next}"));
            }
            Err(error) => return Err(error),
        }
    };
    let written = file.write_all(bytes);
    drop(file);
    written.and_then(|()| fs::rename(&temporary, path)).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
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

        let other = dir.join("reminders.txt.new");
        fs::write(&other, b"other writer").unwrap();
        write_atomically(&path, b"third").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"third");
        assert_eq!(fs::read(other).unwrap(), b"other writer");
        fs::remove_dir_all(&dir).unwrap();
    }
}
