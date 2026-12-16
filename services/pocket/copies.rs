//! Files Pocket saves itself in its own folder, under safe names that never replace anything already there.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The name of a saved copy whose source gave none that is usable.
const FALLBACK: &str = "Dropped file";
/// Longest name kept, in characters, before its extension.
const MAX_STEM: usize = 120;
/// Characters Windows refuses in file names, besides control characters.
const RESERVED: &str = r#"<>:"/\|?*"#;

/// Saves `bytes` in `folder` (created if missing) under `name` made safe, adding ` (2)`, ` (3)`, ... before the
/// extension while a file of that name exists. Returns the new file's path.
pub(super) fn save(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = safe_name(name, bytes);
    let (stem, extension) = split(&name);
    for n in 1..=10_000u32 {
        let candidate = if n == 1 { name.clone() } else { format!("{stem} ({n}){extension}") };
        let path = folder.join(candidate);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists || path.exists() => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) = file.write_all(bytes) {
            drop(file);
            // Created a moment ago by this call, so it is Pocket's own to delete.
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("no free name for \"{name}\"")))
}

/// Whether `path` is a file directly inside Pocket's `folder`: the only place it may delete anything.
pub(super) fn is_own(folder: &Path, path: &Path) -> bool {
    path.file_name().is_some() && path.parent() == Some(folder)
}

/// `name` as a file name Windows takes: no separators, reserved or control characters, no trailing dots or spaces,
/// no device names, not empty; with an extension from the bytes' signature when it has none.
pub(super) fn safe_name(name: &str, bytes: &[u8]) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() || RESERVED.contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']);
    let mut name = if cleaned.is_empty() { FALLBACK.to_string() } else { cleaned.to_string() };
    let (stem, extension) = split(&name);
    if stem.chars().count() > MAX_STEM {
        let stem: String = stem.chars().take(MAX_STEM).collect();
        name = format!("{}{extension}", stem.trim_end_matches(['.', ' ']));
    }
    let device = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered =
        |prefix: &str| device.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    if ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) || numbered("COM") || numbered("LPT") {
        name.insert(0, '_');
    }
    if split(&name).1.is_empty()
        && let Some(extension) = signature(bytes)
    {
        name.push_str(extension);
    }
    name
}

/// The extension of a picture recognised by its first bytes.
fn signature(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(".png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(".jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(".gif")
    } else if bytes.starts_with(b"BM") {
        Some(".bmp")
    } else {
        None
    }
}

/// A name's stem and its extension with the dot (`""` when there is none; a leading dot starts no extension).
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    #[test]
    fn makes_names_safe() {
        assert_eq!(safe_name("photo.png", PNG), "photo.png");
        assert_eq!(safe_name("..\\..\\Windows/win.ini", b""), ".._.._Windows_win.ini");
        assert_eq!(safe_name("a:b?*\"<>|c\n.txt. . ", b""), "a_b______c_.txt");
        assert_eq!(safe_name("", b"plain"), "Dropped file");
        assert_eq!(safe_name(" ... ", PNG), "Dropped file.png");
        assert_eq!(safe_name("photo", &[0xFF, 0xD8, 0xFF, 0xE0]), "photo.jpg");
        assert_eq!(safe_name("anim", b"GIF89a..."), "anim.gif");
        assert_eq!(safe_name("scan", b"BM...."), "scan.bmp");
        assert_eq!(safe_name("notes.txt", PNG), "notes.txt", "an extension it has is kept");
        assert_eq!(safe_name("CON", b""), "_CON");
        assert_eq!(safe_name("com1.txt", b""), "_com1.txt");
        assert_eq!(safe_name("COM10.txt", b""), "COM10.txt");
        let long = safe_name(&format!("{}.txt", "x".repeat(300)), b"");
        assert_eq!(long, format!("{}.txt", "x".repeat(MAX_STEM)));
    }

    #[test]
    fn never_overwrites() {
        let dir = std::env::temp_dir().join(format!("mochi-pocket-copies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("photo.png"), b"the user's").unwrap();
        fs::create_dir(dir.join("photo (3).png")).unwrap();

        let second = save(&dir, "photo.png", PNG).unwrap();
        let fourth = save(&dir, "photo.png", b"other").unwrap();
        let fifth = save(&dir, "photo", PNG).unwrap();
        assert_eq!(second, dir.join("photo (2).png"));
        assert_eq!(fourth, dir.join("photo (4).png"), "a folder of that name is not replaced either");
        assert_eq!(fifth, dir.join("photo (5).png"));
        assert_eq!(fs::read(dir.join("photo.png")).unwrap(), b"the user's");
        assert_eq!(fs::read(&second).unwrap(), PNG);
        assert_eq!(fs::read(&fourth).unwrap(), b"other");

        let nested = dir.join("made");
        assert_eq!(save(&nested, "", b"x").unwrap(), nested.join("Dropped file"), "the folder is created");
        assert!(is_own(&dir, &second));
        assert!(!is_own(&dir, &nested.join("Dropped file")));
        assert!(!is_own(&dir, &dir.join("..")));
        assert!(!is_own(&dir, &dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}
