//! Making a backup of Mochi's settings and lists in one file, and putting one back while the shell is stopped.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use mochi_core::backup::{Backup, FILES, SETTINGS};
use mochi_services::copies;
use mochi_services::store::{state_dir, write_atomically};
use mochi_windows::{locale, shell};

use crate::install::{installed_exe, quit_shell, wait_until_closed};
use crate::{DETACHED_PROCESS, VERSION};

/// No backup comes near this; a larger file is something else.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Saves a backup of the settings at `config` and Mochi's lists under a free name in Documents, and returns where.
pub fn make(config: &Path) -> Result<PathBuf, String> {
    let folder = shell::documents().ok_or("cannot find the Documents folder")?;
    save(&collect(config, &state()?)?, &folder, "Mochi backup")
}

/// Reads the backup at `path`.
pub fn open(path: &Path) -> Result<Backup, String> {
    let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err("this is not a backup of Mochi".into());
    }
    let text = fs::read_to_string(path).map_err(|e| match e.kind() {
        io::ErrorKind::InvalidData => "this is not a backup of Mochi".to_string(),
        _ => e.to_string(),
    })?;
    Backup::read(text.trim_start_matches('\u{feff}'))
}

/// Puts `backup` back: quits the shell, which would write its own lists over it, keeps what is there now in the
/// folder `backups` beside `config`, writes the files and starts the shell again. Returns where the old ones are.
/// Blocks for seconds.
pub fn restore(config: &Path, backup: &Backup) -> Result<PathBuf, String> {
    let state = state()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let was_running = quit_shell();
    let restored = [Some(exe.clone()), installed_exe()]
        .into_iter()
        .flatten()
        .try_for_each(|exe| wait_until_closed(&exe))
        .and_then(|()| replace(config, &state, backup));
    if was_running {
        let started = Command::new(&exe).creation_flags(DETACHED_PROCESS).spawn();
        if let (Err(e), Ok(_)) = (&started, &restored) {
            return Err(format!("the backup is restored, but Mochi did not start again: {e}"));
        }
    }
    restored
}

fn state() -> Result<PathBuf, String> {
    state_dir().map_err(|e| format!("cannot find Mochi's folder: {e}"))
}

fn place(config: &Path, state: &Path, name: &str) -> PathBuf {
    if name == SETTINGS { config.to_path_buf() } else { state.join(name) }
}

fn collect(config: &Path, state: &Path) -> Result<Backup, String> {
    let now = locale::now();
    let made = format!("{}-{:02}-{:02}", now.year, now.month, now.day);
    let mut backup = Backup { made, version: VERSION.into(), ..Backup::default() };
    for (name, _) in FILES {
        match fs::read_to_string(place(config, state, name)) {
            Ok(text) => drop(backup.files.insert(name.into(), text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot read {name}: {e}")),
        }
    }
    Ok(backup)
}

fn save(backup: &Backup, folder: &Path, stem: &str) -> Result<PathBuf, String> {
    copies::save(folder, &format!("{stem} {}.toml", backup.made), backup.text().as_bytes())
        .map_err(|e| format!("cannot write to {}: {e}", folder.display()))
}

/// Writes the files of `backup` over those there, which are saved first; files it does not hold stay as they are.
fn replace(config: &Path, state: &Path, backup: &Backup) -> Result<PathBuf, String> {
    let before = collect(config, state)?;
    let folder = config.parent().unwrap_or(Path::new("")).join("backups");
    let saved = save(&before, &folder, "Before restoring")?;
    let write = |from: &Backup| {
        from.files.iter().try_for_each(|(name, text)| {
            let path = place(config, state, name);
            path.parent().map_or(Ok(()), fs::create_dir_all)?;
            write_atomically(&path, text.as_bytes()).map_err(|e| io::Error::new(e.kind(), format!("{name}: {e}")))
        })
    };
    write(backup).map_err(|e| match write(&before) {
        Ok(()) => format!("nothing is restored: cannot write {e}"),
        Err(_) => format!("only part of it is restored: cannot write {e}. What was there is in {}", saved.display()),
    })?;
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mochi-backup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        dir
    }

    #[test]
    fn a_backup_moves_to_another_pc_and_keeps_what_was_there() {
        let (old, new) = (folder("old"), folder("new"));
        fs::write(old.join(SETTINGS), "[box]\nenabled = false\n").unwrap();
        fs::write(old.join("state\\todo.txt"), "tea\n").unwrap();
        fs::write(old.join("state\\mods.toml"), "allowed\n").unwrap();
        let made = save(&collect(&old.join(SETTINGS), &old.join("state")).unwrap(), &old, "Mochi backup").unwrap();
        let backup = open(&made).unwrap();
        assert_eq!(backup.files.len(), 2, "Mods are allowed again on each PC");

        fs::write(new.join(SETTINGS), "# theirs\n").unwrap();
        fs::write(new.join("state\\box.txt"), "stays\n").unwrap();
        let config = new.join(SETTINGS);
        let first = replace(&config, &new.join("state"), &backup).unwrap();
        assert_eq!(fs::read_to_string(&config).unwrap(), "[box]\nenabled = false\n");
        assert_eq!(fs::read_to_string(new.join("state\\todo.txt")).unwrap(), "tea\n");
        assert_eq!(fs::read_to_string(new.join("state\\box.txt")).unwrap(), "stays\n", "it holds no pins");
        assert_eq!(open(&first).unwrap().files[SETTINGS], "# theirs\n", "the old settings can come back");
        let second = replace(&config, &new.join("state"), &backup).unwrap();
        assert_ne!(first, second, "an earlier copy is never written over");
        for dir in [old, new] {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_restore_that_fails_leaves_everything_as_it_was() {
        let dir = folder("fails");
        let (config, state) = (dir.join(SETTINGS), dir.join("state"));
        fs::write(&config, "# mine\n").unwrap();
        // A folder where a list should go cannot be written over.
        let files = [(SETTINGS, "# new\n"), ("todo.txt", "tea\n")];
        let files = files.iter().map(|(name, text)| (name.to_string(), text.to_string())).collect();
        let backup = Backup { made: "2026-07-14".into(), version: VERSION.into(), files };
        let blocked = state.join("todo.txt");
        let before = collect(&config, &state).unwrap();
        fs::create_dir_all(blocked.join("x")).unwrap();
        assert!(replace(&config, &state, &backup).is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), "# mine\n");
        assert_eq!(before.files.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn other_files_are_no_backup() {
        let dir = folder("other");
        fs::write(dir.join("a.toml"), [0xFF, 0xFE, 0]).unwrap();
        assert!(open(&dir.join("a.toml")).unwrap_err().contains("not a backup"));
        fs::write(dir.join("b.toml"), "\u{feff}backup = 1\n[files]\n\"todo.txt\" = \"tea\"\n").unwrap();
        assert!(open(&dir.join("b.toml")).is_ok(), "a byte order mark is no harm");
        assert!(open(&dir.join("missing.toml")).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
