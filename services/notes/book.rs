//! The notes of one folder: listing them, writing new ones and adding lines.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mochi_core::events::{Note, NotesState};
use mochi_core::notes::title;

use crate::copies;

/// Notes listed, the newest first; older ones stay in the folder.
const MOST: usize = 200;
/// How much of a note is read, bytes.
const SHOWN: u64 = 16 * 1024;

struct Entry {
    note: Note,
    modified: SystemTime,
    size: u64,
}

pub(super) struct Book {
    folder: PathBuf,
    /// The folder is Mochi's own, made with the first note. One the user named has to be there.
    own: bool,
    entries: Vec<Entry>,
    last_id: u64,
    shown: Option<u64>,
    problem: Option<String>,
}

impl Book {
    pub(super) fn new(folder: PathBuf, own: bool) -> Self {
        Self { folder, own, entries: Vec::new(), last_id: 0, shown: None, problem: None }
    }

    pub(super) fn state(&self) -> NotesState {
        NotesState {
            notes: self.entries.iter().map(|entry| entry.note.clone()).collect(),
            shown: self.shown,
            problem: self.problem.clone(),
        }
    }

    pub(super) fn path(&self, id: u64) -> Option<PathBuf> {
        self.entries.iter().find(|entry| entry.note.id == id).map(|entry| PathBuf::from(&entry.note.path))
    }

    /// Says what went wrong, if anything did, until the next command.
    pub(super) fn failed(&mut self, problem: Option<String>) {
        if let Some(problem) = &problem {
            eprintln!("mochi: notes: {problem}");
        }
        self.problem = self.problem.take().or(problem);
    }

    /// Lists the folder again. Files that have not changed keep what was read of them, and every note its id.
    pub(super) fn read(&mut self) {
        self.problem = None;
        let mut files = match list(&self.folder) {
            Ok(files) => files,
            Err(error) if self.own && error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                self.failed(Some(format!("Cannot read {}: {error}", self.folder.display())));
                Vec::new()
            }
        };
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        files.truncate(MOST);
        let mut before = std::mem::take(&mut self.entries);
        for (path, modified, size) in files {
            let place = path.to_string_lossy().into_owned();
            let old = before.iter().position(|entry| entry.note.path == place).map(|at| before.swap_remove(at));
            let id = old.as_ref().map(|entry| entry.note.id);
            if let Some(old) = old.filter(|old| (old.modified, old.size) == (modified, size)) {
                self.entries.push(old);
                continue;
            }
            // A file that cannot be opened now, such as one still in the cloud, is listed without its text.
            let text = start(&path).unwrap_or_default();
            let id = id.unwrap_or_else(|| {
                self.last_id += 1;
                self.last_id
            });
            let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let note = Note { id, title, path: place, text, cut: size > SHOWN };
            self.entries.push(Entry { note, modified, size });
        }
        if self.shown.is_some_and(|id| self.path(id).is_none()) {
            self.shown = None;
        }
    }

    pub(super) fn show(&mut self, id: Option<u64>) {
        self.read();
        self.shown = id.filter(|id| self.path(*id).is_some());
    }

    /// Writes a new note, called after its first words.
    pub(super) fn add(&mut self, text: &str) {
        let written = if self.own || self.folder.is_dir() {
            let name = format!("{}.md", title(text).unwrap_or_else(|| "Note".into()));
            copies::save(&self.folder, &name, format!("{}\n", text.trim()).as_bytes()).map(drop)
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "the folder is not there"))
        };
        self.read();
        self.failed(written.err().map(|error| format!("Could not save the note: {error}")));
    }

    /// Adds a line at the end of the note shown.
    pub(super) fn append(&mut self, line: &str) {
        let Some(path) = self.shown.and_then(|id| self.path(id)) else {
            return self.failed(Some("No note is open to add to".into()));
        };
        let written = append(&path, line);
        self.read();
        self.failed(written.err().map(|error| format!("Could not add to the note: {error}")));
    }
}

fn is_note(path: &Path) -> bool {
    let known = |kind: &std::ffi::OsStr| ["md", "txt", "markdown"].iter().any(|known| kind.eq_ignore_ascii_case(known));
    path.extension().is_some_and(known)
}

fn list(folder: &Path) -> io::Result<Vec<(PathBuf, SystemTime, u64)>> {
    let files = fs::read_dir(folder)?.flatten().filter_map(|entry| {
        let path = entry.path();
        let data = entry.metadata().ok().filter(|data| data.is_file() && is_note(&path))?;
        Some((path, data.modified().unwrap_or(SystemTime::UNIX_EPOCH), data.len()))
    });
    Ok(files.collect())
}

/// The first `SHOWN` bytes of a file as text, without half a character at the end.
fn start(path: &Path) -> io::Result<String> {
    let mut bytes = Vec::new();
    File::open(path)?.take(SHOWN).read_to_end(&mut bytes)?;
    if let Err(error) = std::str::from_utf8(&bytes)
        && error.error_len().is_none()
    {
        bytes.truncate(error.valid_up_to());
    }
    Ok(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').trim_end().to_string())
}

/// Adds `line` to the end of a UTF-8 file, with its kind of line ends. In any other encoding it would come out as
/// rubbish, so those are left alone.
fn append(path: &Path, line: &str) -> io::Result<()> {
    let text = fs::read_to_string(path)?;
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { end };
    OpenOptions::new().append(true).open(path)?.write_all(format!("{gap}{}{end}", line.trim()).as_bytes())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mochi-notes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn titles(book: &Book) -> Vec<String> {
        book.state().notes.into_iter().map(|note| note.title).collect()
    }

    fn age(path: &Path, seconds: u64) {
        let then = SystemTime::now() - Duration::from_secs(seconds);
        File::options().write(true).open(path).unwrap().set_modified(then).unwrap();
    }

    #[test]
    fn writes_adds_and_never_replaces() {
        let dir = folder("write");
        let mut book = Book::new(dir.clone(), true);
        book.read();
        assert_eq!(book.state(), NotesState::default(), "no folder yet is no problem");
        book.add("Plan: 1/2 done?");
        age(&dir.join("Plan_ 1_2 done_.md"), 60);
        book.add("Plan: 1/2 done?");
        assert_eq!(titles(&book), ["Plan_ 1_2 done_ (2)", "Plan_ 1_2 done_"], "the newest first");

        let older = book.state().notes[1].id;
        book.show(Some(older));
        book.append(" and more ");
        let state = book.state();
        assert_eq!((state.shown, &state.problem), (Some(older), &None));
        let note = state.notes.iter().find(|note| note.id == older).unwrap();
        assert_eq!(note.text, "Plan: 1/2 done?\nand more", "it keeps its id as it changes");

        fs::remove_file(&note.path).unwrap();
        book.read();
        assert_eq!((book.state().shown, titles(&book).len()), (None, 1), "a note gone is not shown");
        book.append("lost");
        assert!(book.state().problem.is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lists_only_text_and_keeps_other_encodings_whole() {
        let dir = folder("list");
        fs::create_dir_all(dir.join("inside.md")).unwrap();
        fs::write(dir.join("windows.txt"), "\u{feff}one\r\ntwo").unwrap();
        let utf16: Vec<u8> = "\u{feff}old".encode_utf16().flat_map(u16::to_le_bytes).collect();
        fs::write(dir.join("old.txt"), &utf16).unwrap();
        fs::write(dir.join("photo.png"), "x").unwrap();
        fs::write(dir.join("long.md"), "ż".repeat(20_000)).unwrap();
        let mut book = Book::new(dir.clone(), false);
        book.read();
        let mut listed = titles(&book);
        listed.sort();
        assert_eq!(listed, ["long", "old", "windows"]);
        let id = |title: &str| book.state().notes.iter().find(|note| note.title == title).unwrap().clone();
        let (long, windows, old) = (id("long"), id("windows"), id("old"));
        assert!(long.cut && !windows.cut);
        assert!(long.text.chars().all(|c| c == 'ż'), "no half characters");
        assert_eq!(windows.text, "one\r\ntwo");

        book.show(Some(windows.id));
        book.append("three");
        assert_eq!(fs::read_to_string(dir.join("windows.txt")).unwrap(), "\u{feff}one\r\ntwo\r\nthree\r\n");
        book.show(Some(old.id));
        book.append("new");
        assert!(book.state().problem.is_some());
        assert_eq!(fs::read(dir.join("old.txt")).unwrap(), utf16);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_named_folder_has_to_be_there() {
        let dir = folder("missing");
        let mut book = Book::new(dir.clone(), false);
        book.read();
        assert!(book.state().problem.is_some());
        book.add("hello");
        assert!(book.state().problem.is_some() && !dir.exists());
    }
}
