//! How a pocket item reads in one row, what it carries when dragged, and which items the open look shows.

use mochi_core::drag::Carried;
use mochi_core::events::{PocketItem, PocketKind};
use mochi_ui::glyph;

/// Most items the open look shows: as many as fit the open Blob without scrolling.
pub const MAX_ROWS: usize = 10;

const PICTURES: &[&str] =
    &["png", "jpg", "jpeg", "gif", "bmp", "webp", "heic", "heif", "tif", "tiff", "ico", "svg", "avif"];

/// The first `MAX_ROWS` items, and how many more there are.
pub fn shown(items: &[PocketItem]) -> (&[PocketItem], usize) {
    let count = items.len().min(MAX_ROWS);
    (&items[..count], items.len() - count)
}

/// Files and folders still where they were.
pub fn present_files(items: &[PocketItem]) -> Vec<&PocketItem> {
    items.iter().filter(|i| is_file(i) && !i.missing).collect()
}

pub fn is_file(item: &PocketItem) -> bool {
    matches!(item.kind, PocketKind::File | PocketKind::Folder)
}

/// What dragging or copying the item carries.
pub fn carried(item: &PocketItem) -> Carried {
    match item.kind {
        PocketKind::File | PocketKind::Folder => Carried::File(item.value.clone()),
        PocketKind::Text => Carried::Text(item.value.clone()),
        PocketKind::Link => Carried::Link(item.value.clone()),
    }
}

/// The icon for the item's kind; files with a picture's extension get a picture.
pub fn glyph(item: &PocketItem) -> char {
    match item.kind {
        PocketKind::File if is_picture(&item.value) => glyph::PICTURE,
        PocketKind::File => glyph::FILE,
        PocketKind::Folder => glyph::FOLDER,
        PocketKind::Text => glyph::TEXT,
        PocketKind::Link => glyph::LINK,
    }
}

fn is_picture(path: &str) -> bool {
    let name = file_name(path);
    name.rsplit_once('.').is_some_and(|(_, ext)| PICTURES.iter().any(|p| p.eq_ignore_ascii_case(ext)))
}

/// The item's name: a file's or folder's own name, a link without its scheme and `www.`, a text's first line.
pub fn name(item: &PocketItem) -> &str {
    match item.kind {
        PocketKind::File | PocketKind::Folder => file_name(&item.value),
        PocketKind::Link => short_link(&item.value),
        PocketKind::Text => first_line(&item.value),
    }
}

/// What the row shows after the name: `missing`, `saved` for Pocket's own copy, or a file's parent folder.
pub fn detail(item: &PocketItem) -> Option<&str> {
    if item.missing {
        return Some("missing");
    }
    if item.saved {
        return Some("saved");
    }
    match item.kind {
        PocketKind::File | PocketKind::Folder => parent(&item.value),
        PocketKind::Text | PocketKind::Link => None,
    }
}

fn trimmed_path(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() { path } else { trimmed }
}

/// The last part of a path: `C:\a\b.txt` gives `b.txt`, `D:\` gives `D:`.
fn file_name(path: &str) -> &str {
    let path = trimmed_path(path);
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The name of the folder holding a path: `C:\a\b.txt` gives `a`, `C:\b.txt` gives `C:`.
fn parent(path: &str) -> Option<&str> {
    let (parent, _) = trimmed_path(path).rsplit_once(['\\', '/'])?;
    let name = file_name(parent);
    (!name.is_empty()).then_some(name)
}

fn short_link(url: &str) -> &str {
    let rest = ["https://", "http://"].iter().find_map(|s| url.strip_prefix(s)).unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let short = rest.trim_end_matches('/');
    if short.is_empty() { url } else { short }
}

/// The first line of `text` that is not blank, trimmed.
fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: PocketKind, value: &str) -> PocketItem {
        PocketItem { id: 1, kind, value: value.into(), missing: false, saved: false }
    }

    #[test]
    fn names_and_details() {
        let file = item(PocketKind::File, "C:\\Users\\bt\\Downloads\\report.pdf");
        assert_eq!((name(&file), detail(&file)), ("report.pdf", Some("Downloads")));
        let folder = item(PocketKind::Folder, "C:\\Projects\\mochi\\");
        assert_eq!((name(&folder), detail(&folder)), ("mochi", Some("Projects")));
        let root = item(PocketKind::File, "C:\\notes.txt");
        assert_eq!(detail(&root), Some("C:"));
        let drive = item(PocketKind::Folder, "D:\\");
        assert_eq!((name(&drive), detail(&drive)), ("D:", None));
        let gone = PocketItem { missing: true, ..file.clone() };
        assert_eq!(detail(&gone), Some("missing"));
        let saved = PocketItem { saved: true, ..file };
        assert_eq!(detail(&saved), Some("saved"));
        let link = item(PocketKind::Link, "https://www.rust-lang.org/learn/");
        assert_eq!((name(&link), detail(&link)), ("rust-lang.org/learn", None));
        assert_eq!(name(&item(PocketKind::Link, "http://example.com")), "example.com");
        let text = item(PocketKind::Text, "\n  Shopping list \n- milk");
        assert_eq!((name(&text), detail(&text)), ("Shopping list", None));
    }

    #[test]
    fn kinds_have_icons_and_carry_themselves() {
        assert_eq!(glyph(&item(PocketKind::File, "C:\\a\\photo.JPG")), glyph::PICTURE);
        assert_eq!(glyph(&item(PocketKind::File, "C:\\a.png\\notes")), glyph::FILE);
        assert_eq!(glyph(&item(PocketKind::Folder, "C:\\a")), glyph::FOLDER);
        assert_eq!(glyph(&item(PocketKind::Text, "hi")), glyph::TEXT);
        assert_eq!(glyph(&item(PocketKind::Link, "https://a.b")), glyph::LINK);
        assert_eq!(carried(&item(PocketKind::Folder, "C:\\a")), Carried::File("C:\\a".into()));
        assert_eq!(carried(&item(PocketKind::Text, "hi")), Carried::Text("hi".into()));
        assert_eq!(carried(&item(PocketKind::Link, "https://a.b")), Carried::Link("https://a.b".into()));
    }

    #[test]
    fn shows_at_most_ten() {
        let many: Vec<_> = (0..13).map(|id| PocketItem { id, ..item(PocketKind::Text, "x") }).collect();
        let (rows, more) = shown(&many);
        assert_eq!((rows.len(), rows[0].id, more), (10, 0, 3));
        assert_eq!(shown(&many[..10]).1, 0);
    }
}
