//! The pockets and what each command does to them, and the `pocket.txt` text they are kept in.
//!
//! The file holds `key<tab>value` lines with `\\`, `\t`, `\n` and `\r` escaped in values: `moves`, `current`, then
//! `pocket <name>` followed by that pocket's items, newest first (`file`, `own`, `text`, `link`). Unreadable lines
//! are skipped. Whether a path is a file or a folder, and whether it is still there, is read from disk.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mochi_core::drag::{Carried, Effect};
use mochi_core::events::{PocketItem, PocketKind, PocketState};

use crate::copies;

/// The pocket there always is.
const DEFAULT_NAME: &str = "Pocket";
/// Longest pocket name, in characters.
const MAX_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq)]
struct Item {
    id: u64,
    kind: PocketKind,
    value: String,
    /// A copy Pocket saved in its own folder, which it deletes when the item goes.
    owned: bool,
    missing: bool,
}

impl Item {
    fn is_path(&self) -> bool {
        matches!(self.kind, PocketKind::File | PocketKind::Folder)
    }
}

#[derive(Debug, PartialEq)]
struct Pocket {
    name: String,
    /// Newest first.
    items: Vec<Item>,
}

/// What a dropped or pasted thing becomes, before it gets an id.
#[derive(Debug, PartialEq)]
enum New {
    Path { path: String, owned: bool },
    Text(String),
    Link(String),
}

/// Every pocket, which one is shown, and whether dragging files out moves them.
#[derive(Debug)]
pub(super) struct Pockets {
    /// In the order they were made; never empty.
    list: Vec<Pocket>,
    current: usize,
    moves: bool,
    /// The last id given out; ids are never reused within a run.
    next_id: u64,
    /// Pocket's own folder for saved copies; None when there is no state folder.
    folder: Option<PathBuf>,
    /// Unreferenced saved copies. Only delete them once the new list is on disk.
    retired: Vec<String>,
}

impl Pockets {
    /// One empty pocket named `Pocket`, set to copy.
    pub(super) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            list: vec![Pocket { name: DEFAULT_NAME.into(), items: Vec::new() }],
            current: 0,
            moves: false,
            next_id: 0,
            folder,
            retired: Vec::new(),
        }
    }

    /// Reads the file's text; lines it cannot read are skipped.
    pub(super) fn parse(text: &str, folder: Option<PathBuf>) -> Self {
        let mut pockets = Self { list: Vec::new(), current: 0, moves: false, next_id: 0, folder, retired: Vec::new() };
        let mut current = None;
        let mut target = None;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('\t') else { continue };
            let Some(value) = unescape(value) else { continue };
            let new = match key {
                "moves" => {
                    match value.as_str() {
                        "true" => pockets.moves = true,
                        "false" => pockets.moves = false,
                        _ => {}
                    }
                    continue;
                }
                "current" => {
                    current = Some(value);
                    continue;
                }
                "pocket" => {
                    target = clean_name(&value).map(|name| match pockets.find(&name) {
                        Some(index) => index,
                        None => {
                            pockets.list.push(Pocket { name, items: Vec::new() });
                            pockets.list.len() - 1
                        }
                    });
                    continue;
                }
                "file" | "own" if !value.is_empty() => New::Path { path: value, owned: key == "own" },
                "text" if !value.trim().is_empty() => New::Text(value),
                "link" if !value.trim().is_empty() => New::Link(value),
                _ => continue,
            };
            if let Some(target) = target {
                let item = pockets.item(new);
                pockets.list[target].items.push(item);
            }
        }
        if pockets.list.is_empty() {
            pockets.list.push(Pocket { name: DEFAULT_NAME.into(), items: Vec::new() });
        }
        pockets.current = current.and_then(|name| pockets.find(&name)).unwrap_or(0);
        pockets
    }

    /// The file's text.
    pub(super) fn to_text(&self) -> String {
        let mut text = format!("moves\t{}\ncurrent\t{}\n", self.moves, escape(&self.list[self.current].name));
        for pocket in &self.list {
            text.push_str(&format!("pocket\t{}\n", escape(&pocket.name)));
            for item in &pocket.items {
                let key = match item.kind {
                    PocketKind::File | PocketKind::Folder if item.owned => "own",
                    PocketKind::File | PocketKind::Folder => "file",
                    PocketKind::Text => "text",
                    PocketKind::Link => "link",
                };
                text.push_str(&format!("{key}\t{}\n", escape(&item.value)));
            }
        }
        text
    }

    /// What the interface shows.
    pub(super) fn state(&self) -> PocketState {
        let items = self.list[self.current]
            .items
            .iter()
            .map(|i| PocketItem {
                id: i.id,
                kind: i.kind,
                value: i.value.clone(),
                missing: i.missing,
                saved: i.owned && i.is_path(),
                picture: None,
            })
            .collect();
        PocketState {
            pockets: self.list.iter().map(|p| (p.name.clone(), p.items.len())).collect(),
            current: self.current,
            items,
            moves: self.moves,
        }
    }

    pub(super) fn moves(&self) -> bool {
        self.moves
    }

    /// Puts things in the pocket shown, newest on top; something already there moves to the top instead.
    pub(super) fn add(&mut self, carried: Vec<Carried>) -> bool {
        let mut changed = false;
        for thing in carried {
            let new = match thing {
                Carried::File(path) if !path.is_empty() => New::Path { path, owned: false },
                Carried::Data { name, bytes } => {
                    let Some(folder) = &self.folder else {
                        eprintln!("mochi: no folder to keep \"{name}\" in the pocket");
                        continue;
                    };
                    match copies::save(folder, &name, &bytes) {
                        Ok(path) => New::Path { path: path.to_string_lossy().into_owned(), owned: true },
                        Err(error) => {
                            eprintln!("mochi: cannot keep \"{name}\" in the pocket: {error}");
                            continue;
                        }
                    }
                }
                Carried::Text(text) if !text.trim().is_empty() => classify(text),
                Carried::Link(link) if !link.trim().is_empty() => New::Link(link.trim().to_string()),
                _ => {
                    eprintln!("mochi: nothing to put in the pocket");
                    continue;
                }
            };
            let items = &self.list[self.current].items;
            if let Some(index) = items.iter().position(|item| same(item, &new)) {
                let mut item = self.list[self.current].items.remove(index);
                if let New::Path { owned, .. } = new {
                    changed |= probe(&mut item);
                    if owned && !item.owned {
                        item.owned = true;
                        changed = true;
                    }
                }
                self.list[self.current].items.insert(0, item);
                changed |= index != 0;
            } else {
                let item = self.item(new);
                self.list[self.current].items.insert(0, item);
                changed = true;
            }
        }
        changed
    }

    /// What to put on the clipboard for the item `id` in the pocket shown, or every file there; None (after saying
    /// why) when there is nothing to copy. Missing files are not copied.
    pub(super) fn copy(&self, id: Option<u64>) -> Option<Vec<Carried>> {
        let items = &self.list[self.current].items;
        let carried: Vec<Carried> = match id {
            Some(id) => {
                let Some(item) = items.iter().find(|i| i.id == id) else {
                    eprintln!("mochi: no pocket item {id}");
                    return None;
                };
                match item.kind {
                    _ if item.missing => {
                        eprintln!("mochi: \"{}\" is no longer there", item.value);
                        return None;
                    }
                    PocketKind::File | PocketKind::Folder => vec![Carried::File(item.value.clone())],
                    PocketKind::Text => vec![Carried::Text(item.value.clone())],
                    PocketKind::Link => vec![Carried::Link(item.value.clone())],
                }
            }
            None => {
                items.iter().filter(|i| i.is_path() && !i.missing).map(|i| Carried::File(i.value.clone())).collect()
            }
        };
        if carried.is_empty() {
            eprintln!("mochi: no files in the pocket to copy");
            return None;
        }
        Some(carried)
    }

    /// Takes an item out of its pocket, deleting it only if it is a copy Pocket saved itself.
    pub(super) fn remove(&mut self, id: u64) -> bool {
        let found = self
            .list
            .iter()
            .enumerate()
            .find_map(|(p, pocket)| pocket.items.iter().position(|i| i.id == id).map(|index| (p, index)));
        let Some((pocket, index)) = found else {
            eprintln!("mochi: no pocket item {id}");
            return false;
        };
        let item = self.list[pocket].items.remove(index);
        self.forget(vec![item]);
        true
    }

    /// Takes everything out of the pocket shown.
    pub(super) fn clear(&mut self) -> bool {
        let items = std::mem::take(&mut self.list[self.current].items);
        let changed = !items.is_empty();
        self.forget(items);
        changed
    }

    /// Forgets the pocket shown and shows the one before it; the last one left is emptied instead.
    pub(super) fn delete(&mut self) -> bool {
        if self.list.len() == 1 {
            return self.clear();
        }
        let pocket = self.list.remove(self.current);
        self.current = self.current.saturating_sub(1);
        self.forget(pocket.items);
        true
    }

    pub(super) fn set_moves(&mut self, moves: bool) -> bool {
        std::mem::replace(&mut self.moves, moves) != moves
    }

    /// Makes a pocket and shows it; a name that exists (ignoring case) just shows that pocket.
    pub(super) fn new_pocket(&mut self, name: &str) -> bool {
        let Some(name) = checked_name(name) else { return false };
        match self.find(&name) {
            Some(index) => std::mem::replace(&mut self.current, index) != index,
            None => {
                self.list.push(Pocket { name, items: Vec::new() });
                self.current = self.list.len() - 1;
                true
            }
        }
    }

    /// Shows the pocket with this name, ignoring case.
    pub(super) fn switch(&mut self, name: &str) -> bool {
        match self.find(name.trim()) {
            Some(index) => std::mem::replace(&mut self.current, index) != index,
            None => {
                eprintln!("mochi: no pocket named \"{}\"", name.trim());
                false
            }
        }
    }

    /// Renames the pocket shown, unless another pocket has that name (ignoring case).
    pub(super) fn rename(&mut self, name: &str) -> bool {
        let Some(name) = checked_name(name) else { return false };
        if self.find(&name).is_some_and(|index| index != self.current) {
            eprintln!("mochi: there is a pocket named \"{name}\" already");
            return false;
        }
        std::mem::replace(&mut self.list[self.current].name, name.clone()) != name
    }

    /// After items were dragged out: a file that is no longer where it was went with the drag, and text or links go
    /// when dragging moves. Nothing is deleted.
    pub(super) fn dragged(&mut self, ids: &[u64], effect: Effect) -> bool {
        let moved_text = self.moves && effect != Effect::None;
        let mut changed = false;
        for pocket in &mut self.list {
            let before = pocket.items.len();
            pocket.items.retain(|item| {
                if !ids.contains(&item.id) {
                    return true;
                }
                if item.is_path() { Path::new(&item.value).try_exists().unwrap_or(true) } else { !moved_text }
            });
            changed |= pocket.items.len() != before;
        }
        changed
    }

    /// Looks again at which files and folders are there; true when any changed.
    pub(super) fn refresh(&mut self) -> bool {
        let mut changed = false;
        for item in self.list.iter_mut().flat_map(|p| &mut p.items).filter(|i| i.is_path()) {
            changed |= probe(item);
        }
        changed
    }

    /// Pass responsibility for a shared copy to another pocket, or retire it if this was the last reference.
    fn forget(&mut self, gone: Vec<Item>) {
        let Some(folder) = &self.folder else { return };
        for item in gone {
            let path = Path::new(&item.value);
            if !item.owned || !item.is_path() || !copies::is_own(folder, path) {
                continue;
            }
            if let Some(other) = self
                .list
                .iter_mut()
                .flat_map(|p| &mut p.items)
                .find(|i| i.is_path() && i.value.eq_ignore_ascii_case(&item.value))
            {
                other.owned = true;
            } else {
                self.retired.push(item.value);
            }
        }
    }

    pub(super) fn save(&mut self, path: &Path) -> io::Result<()> {
        // On failure the previous list still refers to these files. Never retry a deletion by a stale path.
        let retired = std::mem::take(&mut self.retired);
        crate::store::write_atomically(path, self.to_text().as_bytes())?;
        for copy in retired {
            match fs::remove_file(&copy) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => eprintln!("mochi: cannot delete the pocket's copy \"{copy}\": {error}"),
            }
        }
        Ok(())
    }

    /// The pocket with this name, ignoring case.
    fn find(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|p| p.name.to_lowercase() == name.to_lowercase())
    }

    fn item(&mut self, new: New) -> Item {
        self.next_id += 1;
        let (kind, value, owned) = match new {
            New::Path { path, owned } => (PocketKind::File, path, owned),
            New::Text(text) => (PocketKind::Text, text, false),
            New::Link(link) => (PocketKind::Link, link, false),
        };
        let mut item = Item { id: self.next_id, kind, value, owned, missing: false };
        if item.is_path() {
            probe(&mut item);
        }
        item
    }
}

/// Reads whether a path item is a file or a folder and whether it is there; a missing one keeps its kind.
fn probe(item: &mut Item) -> bool {
    let before = (item.kind, item.missing, item.owned);
    match fs::metadata(&item.value) {
        Ok(meta) => {
            item.kind = if meta.is_dir() { PocketKind::Folder } else { PocketKind::File };
            item.missing = false;
        }
        Err(error) => {
            item.missing = true;
            // A replacement appearing later at the same path would not be our copy.
            if error.kind() == io::ErrorKind::NotFound {
                item.owned = false;
            }
        }
    }
    (item.kind, item.missing, item.owned) != before
}

/// Text that is one http(s) address is a link, one line that is the full path of something on disk is that file or
/// folder, and anything else is text.
fn classify(text: String) -> New {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let scheme = ["http://", "https://"].iter().find(|s| lower.starts_with(*s));
    if let Some(scheme) = scheme
        && trimmed.len() > scheme.len()
        && !trimmed.contains(char::is_whitespace)
    {
        return New::Link(trimmed.to_string());
    }
    let unquoted = trimmed.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(trimmed);
    let path = Path::new(unquoted);
    if !unquoted.contains(['\n', '\r']) && path.is_absolute() && path.exists() {
        return New::Path { path: unquoted.to_string(), owned: false };
    }
    New::Text(text)
}

/// Whether `item` is what `new` would add.
fn same(item: &Item, new: &New) -> bool {
    match new {
        New::Path { path, .. } => item.is_path() && item.value.eq_ignore_ascii_case(path),
        New::Text(text) => item.kind == PocketKind::Text && item.value == *text,
        New::Link(link) => item.kind == PocketKind::Link && item.value == *link,
    }
}

/// A pocket name as given by the user, or None after saying what is wrong with it.
fn checked_name(name: &str) -> Option<String> {
    let checked = clean_name(name);
    if checked.is_none() {
        eprintln!("mochi: a pocket name needs 1 to {MAX_NAME} characters on one line, not \"{}\"", name.trim());
    }
    checked
}

/// `name` trimmed, when it is 1 to 40 characters without control characters.
fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    let count = name.chars().count();
    (count > 0 && count <= MAX_NAME && !name.contains(char::is_control)).then(|| name.to_string())
}

fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => escaped.push_str("\\\\"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// None for an unknown escape or a backslash at the end.
fn unescape(value: &str) -> Option<String> {
    let mut text = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        text.push(match c {
            '\\' => match chars.next()? {
                '\\' => '\\',
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                _ => return None,
            },
            c => c,
        });
    }
    Some(text)
}

/// The pockets in `path`, with copies in `folder`; one empty pocket when the file does not exist yet.
pub(super) fn load(path: &Path, folder: Option<PathBuf>) -> io::Result<Pockets> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Pockets::parse(&text, folder)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Pockets::new(folder)),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mochi-pocket-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).to_string_lossy().into_owned()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn values(pockets: &Pockets) -> Vec<(PocketKind, String, bool)> {
        pockets.state().items.into_iter().map(|i| (i.kind, i.value, i.missing)).collect()
    }

    fn names(pockets: &Pockets) -> Vec<(String, usize)> {
        pockets.state().pockets
    }

    #[test]
    fn reads_what_it_writes() {
        let temp = Temp::new("file");
        let folder = temp.0.join("pocket");
        fs::write(temp.path("notes.txt"), "x").unwrap();
        fs::create_dir(temp.path("photos")).unwrap();
        let mut pockets = Pockets::new(Some(folder.clone()));
        let awkward = "tab\there\nnew line\r\nback\\slash \\t not a tab\\";
        pockets.add(vec![
            Carried::File(temp.path("notes.txt")),
            Carried::File(temp.path("photos")),
            Carried::File(temp.path("gone.txt")),
            Carried::Text(awkward.into()),
            Carried::Link("https://example.com/a\\b".into()),
            Carried::Data { name: "photo.png".into(), bytes: b"\x89PNG\r\n\x1a\n".to_vec() },
        ]);
        assert!(pockets.new_pocket("Work\\stuff"));
        pockets.add(vec![Carried::Text("second".into())]);
        assert!(!pockets.switch("work\\STUFF"), "already shown");
        assert!(pockets.set_moves(true));

        let text = pockets.to_text();
        let loaded = Pockets::parse(&text, Some(folder.clone()));
        assert_eq!(loaded.to_text(), text);
        assert_eq!(loaded.state(), pockets.state());
        assert_eq!(names(&loaded), [("Pocket".to_string(), 6), ("Work\\stuff".to_string(), 1)]);
        assert!(loaded.moves());

        let mut first = Pockets::parse(&text, Some(folder.clone()));
        first.switch("pocket");
        let photo = folder.join("photo.png").to_string_lossy().into_owned();
        assert_eq!(
            values(&first),
            [
                (PocketKind::File, photo, false),
                (PocketKind::Link, "https://example.com/a\\b".into(), false),
                (PocketKind::Text, awkward.into(), false),
                (PocketKind::File, temp.path("gone.txt"), true),
                (PocketKind::Folder, temp.path("photos"), false),
                (PocketKind::File, temp.path("notes.txt"), false),
            ]
        );
        assert!(first.list[0].items[0].owned && !first.list[0].items[1..].iter().any(|i| i.owned));
    }

    #[test]
    fn skips_unreadable_lines() {
        let text = "garbage\ntext\tbefore any pocket\nmoves\tmaybe\npocket\t\npocket\tA\ntext\tbad \\q escape\n\
                    text\tends in \\\ntext\t   \nsome\tthing\ntext\tok\\tfine\ncurrent\tnone such\n";
        let pockets = Pockets::parse(text, None);
        assert_eq!(names(&pockets), [("A".to_string(), 1)]);
        assert_eq!(values(&pockets), [(PocketKind::Text, "ok\tfine".to_string(), false)]);
        assert!(!pockets.moves());
        assert_eq!(names(&Pockets::parse("", None)), [("Pocket".to_string(), 0)]);
    }

    #[test]
    fn classifies_added_text() {
        let temp = Temp::new("classify");
        fs::write(temp.path("a.txt"), "x").unwrap();
        let file = temp.path("a.txt");
        assert_eq!(classify("https://example.com/x?y=1".into()), New::Link("https://example.com/x?y=1".into()));
        assert_eq!(classify("  HTTP://example.com \n".into()), New::Link("HTTP://example.com".into()));
        assert_eq!(classify("see https://example.com".into()), New::Text("see https://example.com".into()));
        assert_eq!(classify("https://".into()), New::Text("https://".into()));
        assert_eq!(classify("ftp://example.com".into()), New::Text("ftp://example.com".into()));
        assert_eq!(classify(format!(" {file}\r\n")), New::Path { path: file.clone(), owned: false });
        assert_eq!(classify(format!("\"{file}\"")), New::Path { path: file.clone(), owned: false });
        assert_eq!(classify(temp.path("")), New::Path { path: temp.path(""), owned: false }, "folders too");
        assert_eq!(classify(temp.path("none.txt")), New::Text(temp.path("none.txt")));
        assert_eq!(classify(format!("{file}\n{file}")), New::Text(format!("{file}\n{file}")));
        assert_eq!(classify("a.txt".into()), New::Text("a.txt".into()), "not a full path");

        let mut pockets = Pockets::new(None);
        assert!(pockets.add(vec![Carried::Text(file.clone()), Carried::Text("hello".into())]));
        assert!(!pockets.add(vec![Carried::Text("hello".into())]), "already on top");
        assert!(pockets.add(vec![Carried::File(temp.path("A.TXT"))]), "the same file moves to the top");
        assert!(!pockets.add(vec![Carried::Text("  ".into()), Carried::Data { name: "x".into(), bytes: vec![] }]));
        assert_eq!(values(&pockets), [(PocketKind::File, file, false), (PocketKind::Text, "hello".to_string(), false)]);
    }

    #[test]
    fn deletes_only_its_own_copies() {
        let temp = Temp::new("remove");
        let folder = temp.0.join("pocket");
        let mine = temp.path("mine.txt");
        fs::write(&mine, "user").unwrap();
        let mut pockets = Pockets::new(Some(folder.clone()));
        pockets.add(vec![
            Carried::File(mine.clone()),
            Carried::Data { name: "a.txt".into(), bytes: b"1".to_vec() },
            Carried::Data { name: "a.txt".into(), bytes: b"2".to_vec() },
        ]);
        let ids: Vec<u64> = pockets.state().items.iter().map(|i| i.id).collect();
        let (first, user) = (ids[1], ids[2]);

        assert!(pockets.remove(user));
        assert!(fs::exists(&mine).unwrap(), "a user's file stays");
        assert!(pockets.remove(first));
        let path = temp.0.join("pocket.txt");
        pockets.save(&path).unwrap();
        assert!(!folder.join("a.txt").exists());
        assert!(folder.join("a (2).txt").exists(), "only that copy goes");
        assert!(!pockets.remove(first), "gone already");

        // A copy that is also held by another pocket stays until both forget it.
        let copy = folder.join("a (2).txt").to_string_lossy().into_owned();
        pockets.new_pocket("Other");
        pockets.add(vec![Carried::File(copy.clone())]);
        pockets.switch("Pocket");
        assert!(pockets.clear());
        pockets.save(&path).unwrap();
        assert!(fs::exists(&copy).unwrap());
        let mut reloaded = load(&path, Some(folder.clone())).unwrap();
        reloaded.switch("Other");
        assert!(reloaded.state().items[0].saved);
        assert!(reloaded.clear());
        reloaded.save(&path).unwrap();
        assert!(!fs::exists(&copy).unwrap());

        // An `own` line pointing outside Pocket's folder deletes nothing.
        let text = format!("pocket\tP\nown\t{}\nown\t{}\n", escape(&mine), escape(&temp.path("pocket\\..\\mine.txt")));
        let mut forged = Pockets::parse(&text, Some(folder));
        assert!(forged.clear());
        forged.save(&path).unwrap();
        assert!(fs::exists(&mine).unwrap());
    }

    #[test]
    fn a_failed_save_does_not_break_the_previous_list() {
        let temp = Temp::new("save-failure");
        let folder = temp.0.join("pocket");
        let path = temp.0.join("pocket.txt");
        let mut pockets = Pockets::new(Some(folder.clone()));
        pockets.add(vec![Carried::Data { name: "photo.png".into(), bytes: b"original".to_vec() }]);
        pockets.save(&path).unwrap();
        pockets.clear();
        assert!(pockets.save(&temp.0.join("absent").join("pocket.txt")).is_err());
        let previous = load(&path, Some(folder)).unwrap();
        assert_eq!(fs::read(&previous.state().items[0].value).unwrap(), b"original");
    }

    #[test]
    fn readding_the_first_file_reports_changed_availability() {
        let temp = Temp::new("readd");
        let file = temp.path("a.txt");
        let mut pockets = Pockets::new(None);
        pockets.add(vec![Carried::File(file.clone())]);
        assert!(pockets.state().items[0].missing);
        fs::write(&file, "here").unwrap();
        assert!(pockets.add(vec![Carried::File(file)]));
        assert!(!pockets.state().items[0].missing);
    }

    #[test]
    fn dragged_out_items() {
        let temp = Temp::new("dragged");
        let (stays, moved) = (temp.path("stays.txt"), temp.path("moved.txt"));
        fs::write(&stays, "x").unwrap();
        fs::write(&moved, "x").unwrap();
        let mut pockets = Pockets::new(None);
        pockets.add(vec![
            Carried::File(stays.clone()),
            Carried::File(moved.clone()),
            Carried::Text("note".into()),
            Carried::Link("https://example.com".into()),
        ]);
        let ids: Vec<u64> = pockets.state().items.iter().map(|i| i.id).collect();

        fs::rename(&moved, temp.path("elsewhere.txt")).unwrap();
        assert!(pockets.dragged(&ids, Effect::None), "a file that went is taken out, even when Explorer says none");
        assert!(fs::exists(temp.path("elsewhere.txt")).unwrap(), "and nothing is deleted");
        assert!(!pockets.dragged(&ids, Effect::Copy), "text stays while dragging copies");
        assert_eq!(pockets.state().items.len(), 3);

        pockets.set_moves(true);
        assert!(!pockets.dragged(&ids, Effect::None), "a drop that did nothing keeps text");
        assert!(pockets.dragged(&ids[1..], Effect::Move));
        assert_eq!(
            values(&pockets),
            [(PocketKind::Link, "https://example.com".to_string(), false), (PocketKind::File, stays, false)]
        );
    }

    #[test]
    fn refresh_and_copy() {
        let temp = Temp::new("refresh");
        let file = temp.path("a.txt");
        fs::write(&file, "x").unwrap();
        let mut pockets = Pockets::new(None);
        pockets.add(vec![Carried::File(file.clone()), Carried::File(temp.path("b.txt")), Carried::Text("t".into())]);
        let ids: Vec<u64> = pockets.state().items.iter().map(|i| i.id).collect();
        assert!(!pockets.refresh());
        assert_eq!(pockets.copy(None), Some(vec![Carried::File(file.clone())]), "missing files are not copied");
        assert_eq!(pockets.copy(Some(ids[0])), Some(vec![Carried::Text("t".into())]));
        assert_eq!(pockets.copy(Some(ids[1])), None);
        fs::write(temp.path("b.txt"), "x").unwrap();
        assert!(pockets.refresh());
        assert_eq!(pockets.copy(Some(ids[1])), Some(vec![Carried::File(temp.path("b.txt"))]));
    }

    #[test]
    fn names_pockets() {
        let mut pockets = Pockets::new(None);
        assert!(!pockets.new_pocket("   "));
        assert!(!pockets.new_pocket(&"x".repeat(41)));
        assert!(!pockets.new_pocket("two\nlines"));
        assert!(pockets.new_pocket(&format!(" {} ", "é".repeat(40))));
        assert!(pockets.new_pocket(" Work "));
        assert!(pockets.switch("POCKET"));
        assert!(pockets.new_pocket("work"), "an existing name switches to it");
        assert_eq!(pockets.state().current, 2);
        assert_eq!(pockets.state().pockets.len(), 3);
        assert!(!pockets.switch("nope"));

        assert!(!pockets.rename("pocket"), "another pocket has that name");
        assert!(pockets.rename("WORK"), "its own name in other case");
        assert!(!pockets.rename("WORK"));
        assert!(pockets.rename("Jobs"));
        assert_eq!(names(&pockets)[2].0, "Jobs");

        pockets.add(vec![Carried::Text("x".into())]);
        assert!(pockets.delete());
        assert_eq!(pockets.state().current, 1);
        assert!(pockets.delete());
        assert_eq!(pockets.state().current, 0);
        assert!(!pockets.delete(), "the last pocket is empty already");
        pockets.add(vec![Carried::Text("y".into())]);
        assert!(pockets.delete());
        assert_eq!(names(&pockets), [("Pocket".to_string(), 0)], "the last pocket is emptied, not removed");
    }
}
