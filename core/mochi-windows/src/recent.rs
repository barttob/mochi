//! The files the user opened last, as Windows remembers them, and what to call the user.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Recent, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::PWSTR;

use crate::com::Com;
use crate::tasks;

/// Shortcuts read at most: many of the newest may point at folders or at files since deleted.
const LOOK_AT: usize = 80;

/// Full paths of the last `count` files opened, newest first: Windows keeps a shortcut to each in its Recent folder,
/// unless the user switched that off. Folders and files that are gone are left out. Reads the disk.
pub fn files(count: usize) -> Vec<String> {
    let Ok(folder) = (unsafe { SHGetKnownFolderPath(&FOLDERID_Recent, KF_FLAG_DEFAULT, None) }) else {
        return Vec::new();
    };
    // SAFETY: on success the shell returns a valid null-terminated string, which this process then owns.
    let path = unsafe { folder.to_hstring() };
    unsafe { CoTaskMemFree(Some(folder.0.cast_const().cast())) };
    files_in(Path::new(&path.to_os_string()), count)
}

fn files_in(folder: &Path, count: usize) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut links: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .map(|entry| (entry.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), entry.path()))
        .filter(|(_, path)| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lnk")))
        .collect();
    links.sort_by(|a, b| b.cmp(a));
    // One apartment for every shortcut read below.
    let _com = Com::init_single_threaded();
    let mut seen = HashSet::new();
    links
        .iter()
        .take(LOOK_AT)
        .filter_map(|(_, link)| tasks::read_link(link))
        .map(|link| link.target)
        // Asking a server that is off whether the file is still there can take half a minute.
        .filter(|target| !target.is_empty() && !target.starts_with(r"\\") && Path::new(target).is_file())
        .filter(|target| seen.insert(target.to_lowercase()))
        .take(count)
        .collect()
}

/// The user's display name, else the account's name; empty when Windows has neither. May ask a domain's server.
pub fn user_name() -> String {
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    if unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(buffer.as_mut_ptr())), &mut length) } {
        let name = String::from_utf16_lossy(&buffer[..(length as usize).min(buffer.len())]);
        let name = name.trim_matches(['\0', ' ']);
        if !name.is_empty() {
            return name.to_string();
        }
    }
    std::env::var("USERNAME").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn lists_the_newest_files_once_without_folders_or_missing_ones() {
        let folder = std::env::temp_dir().join(format!("mochi-recent-{}", std::process::id()));
        let recent = folder.join("Recent");
        std::fs::create_dir_all(&recent).unwrap();
        let now = SystemTime::now();
        let link = |name: &str, target: &Path, age: u64| {
            let path = recent.join(name);
            crate::shortcut::create(&path, target, "", "").unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(now - Duration::from_secs(age)).unwrap();
        };
        let file = |name: &str| {
            let path = folder.join(name);
            std::fs::write(&path, "x").unwrap();
            path
        };
        let (old, new, gone) = (file("old.txt"), file("new.txt"), file("gone.txt"));
        link("old.lnk", &old, 30);
        link("new.lnk", &new, 10);
        link("new again.lnk", &new, 20);
        link("gone.lnk", &gone, 5);
        link("folder.lnk", &folder, 1);
        std::fs::write(recent.join("desktop.ini"), "").unwrap();
        std::fs::remove_file(&gone).unwrap();

        let names = |count| -> Vec<String> {
            let name = |path: &String| Path::new(path).file_name().unwrap().to_string_lossy().into_owned();
            files_in(&recent, count).iter().map(name).collect()
        };
        assert_eq!(names(10), ["new.txt", "old.txt"]);
        assert_eq!(names(1), ["new.txt"]);
        assert!(files_in(&folder.join("nowhere"), 5).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_user_has_a_name() {
        assert!(!user_name().is_empty());
    }
}
