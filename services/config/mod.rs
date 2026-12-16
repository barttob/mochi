//! Watching mochi.toml: its text now and after every change, as `Event::Config`.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mochi_core::events::{ConfigFile, Event};
use mochi_windows::filewatch::FileWatch;

use crate::Sink;

/// An editor may still hold the file locked right after saving; reading is retried this often, this far apart.
const LOCKED_RETRIES: u32 = 5;
const LOCKED_WAIT: Duration = Duration::from_millis(50);
/// ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
const LOCKED_ERRORS: [i32; 2] = [32, 33];

/// Keeps mochi.toml watched; dropping it stops the watch and its thread.
pub struct ConfigWatch {
    _watch: FileWatch,
}

/// Sends the config file's state now and after each change; the file is read on the watch thread. Creates the
/// file's folder when missing, so the file itself may appear later.
pub fn watch_config(path: PathBuf, sink: Sink) -> mochi_windows::Result<ConfigWatch> {
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)?;
    }
    let (watched, on_change) = (path.clone(), sink.clone());
    // Watch first, then read: a change in between is then reported rather than missed.
    let watch = FileWatch::start(&path, move || {
        on_change.send(Event::Config(read(&watched)));
    })?;
    sink.send(Event::Config(read(&path)));
    Ok(ConfigWatch { _watch: watch })
}

fn read(path: &Path) -> ConfigFile {
    let mut attempt = 0;
    loop {
        match std::fs::read_to_string(path) {
            // Notepad and others may start the file with a byte order mark.
            Ok(text) => return ConfigFile::Text(text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text)),
            Err(e) if e.kind() == ErrorKind::NotFound => return ConfigFile::Missing,
            Err(e) if attempt < LOCKED_RETRIES && e.raw_os_error().is_some_and(|c| LOCKED_ERRORS.contains(&c)) => {
                attempt += 1;
                std::thread::sleep(LOCKED_WAIT);
            }
            Err(e) if e.kind() == ErrorKind::InvalidData => {
                return ConfigFile::Unreadable("the file is not UTF-8 text".into());
            }
            Err(e) => return ConfigFile::Unreadable(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn reports_the_file_as_it_changes() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let folder = std::env::temp_dir().join(format!("mochi-config-{}-{nanos}", std::process::id()));
        let path = folder.join("mochi.toml");
        let (tx, rx) = mpsc::channel();
        let watch = watch_config(path.clone(), Sink::detached(tx)).unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(5)).expect("a config event");
        assert_eq!(next(), Event::Config(ConfigFile::Missing));
        std::fs::write(&path, "\u{feff}[bar]\n").unwrap();
        assert_eq!(next(), Event::Config(ConfigFile::Text("[bar]\n".into())));
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(matches!(next(), Event::Config(ConfigFile::Unreadable(_))));
        drop(watch);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
